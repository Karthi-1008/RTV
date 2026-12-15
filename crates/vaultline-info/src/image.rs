//! Still-image headers: JPEG, PNG, GIF, WebP, BMP, ICO, TIFF/RAW, JPEG XL,
//! JPEG 2000 and SVG. Bit depth, colour model, alpha, animation, resolution,
//! colour profile and HDR signalling are the point.

use std::fs::File;

use crate::bytes::*;
use crate::color;
use crate::{icc, tiff, Report, Section};

fn add_profile(rep: &mut Report, profile: Option<icc::Profile>, embedded_name: Option<String>) {
    let mut sec = Section::new("Color profile");
    match profile {
        Some(p) => {
            sec.add("Name", if p.name.is_empty() { "(unnamed)".to_string() } else { p.name });
            sec.add("Class", p.class);
            sec.add("Color space", p.space);
            sec.add("Connection space", p.pcs);
            sec.add("ICC version", p.version);
        }
        None => match embedded_name {
            Some(n) => sec.add("Name", format!("{n} (embedded)")),
            None => sec.add("Embedded profile", "none (viewers assume sRGB)"),
        },
    }
    rep.push(sec);
}

fn tiff_exif(rep: &mut Report, exif: &[u8], img: &mut Section) {
    if let Some(summary) = tiff::read(exif, rep) {
        if let Some(o) = summary.orientation {
            if o != 1 {
                img.add("Orientation (EXIF)", format!("{o}"));
            }
        }
    }
}

// --- JPEG -------------------------------------------------------------------------

pub fn jpeg(b: &[u8], rep: &mut Report) {
    let mut img = Section::new("Image");
    let mut meta = Section::new("Metadata");

    let mut at = 2usize;
    let mut sof: Option<(u8, u8, u16, u16, Vec<(u8, u8)>)> = None; // marker, precision, h, w, comps
    let mut adobe: Option<u8> = None;
    let mut jfif: Option<(u8, u8, u8, u16, u16)> = None;
    let mut icc_chunks: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut exif: Option<Vec<u8>> = None;
    let mut guard = 0;

    while at + 4 <= b.len() && guard < 400 {
        guard += 1;
        if b[at] != 0xFF {
            at += 1;
            continue;
        }
        let marker = b[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            at += 2;
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let Some(len) = be16(b, at + 2).map(|l| l as usize) else { break };
        if len < 2 {
            break;
        }
        let seg_end = (at + 2 + len).min(b.len());
        let seg = &b[(at + 4).min(seg_end)..seg_end];

        match marker {
            0xE0 if seg.starts_with(b"JFIF\0") && seg.len() >= 12 => {
                jfif = Some((seg[5], seg[6], seg[7], be16(seg, 8).unwrap_or(0), be16(seg, 10).unwrap_or(0)));
            }
            0xE1 if seg.starts_with(b"Exif\0\0") => exif = Some(seg[6..].to_vec()),
            0xE1 if seg.starts_with(b"http://ns.adobe.com/xap/1.0/") => meta.add("XMP", "present"),
            0xE2 if seg.starts_with(b"ICC_PROFILE\0") && seg.len() > 14 => {
                icc_chunks.push((seg[12], seg[14..].to_vec()));
            }
            0xED => meta.add("IPTC / Photoshop", "present"),
            0xEE if seg.starts_with(b"Adobe") && seg.len() >= 12 => adobe = Some(seg[11]),
            0xFE => meta.add("Comment", String::from_utf8_lossy(seg).trim().to_string()),
            m @ 0xC0..=0xCF if m != 0xC4 && m != 0xC8 && m != 0xCC && seg.len() >= 6 => {
                let n = seg[5] as usize;
                let comps: Vec<(u8, u8)> = (0..n)
                    .filter_map(|i| Some((*seg.get(6 + i * 3)?, *seg.get(7 + i * 3)?)))
                    .collect();
                sof = Some((m, seg[0], be16(seg, 1).unwrap_or(0), be16(seg, 3).unwrap_or(0), comps));
            }
            _ => {}
        }
        at += 2 + len;
    }

    img.add("Format", "JPEG");
    if let Some((marker, precision, h, w, comps)) = &sof {
        img.add("Format profile", match marker {
            0xC0 => "Baseline",
            0xC1 => "Extended sequential",
            0xC2 => "Progressive",
            0xC3 => "Lossless",
            0xC9 | 0xCA => "Arithmetic coding",
            _ => "Other",
        });
        img.add("Width", format!("{w} pixels"));
        img.add("Height", format!("{h} pixels"));
        img.add("Display aspect ratio", aspect(*w as u32, *h as u32));
        img.add("Bit depth", format!("{precision} bits per channel"));
        if *precision > 8 {
            img.add("Note", "More than 8 bits per sample: many decoders cannot open this file");
        }
        img.add("Channels", comps.len().to_string());

        let rgb_ids = comps.len() == 3 && comps[0].0 == b'R' && comps[1].0 == b'G' && comps[2].0 == b'B';
        let space = match comps.len() {
            1 => "Grayscale",
            3 if adobe == Some(0) || rgb_ids => "RGB",
            3 => "YCbCr",
            4 if adobe == Some(2) => "YCCK",
            4 => "CMYK",
            _ => "Unknown",
        };
        img.add("Color space", space);
        if space == "YCbCr" && comps.len() == 3 {
            let (h0, v0) = (comps[0].1 >> 4, comps[0].1 & 15);
            let (h1, v1) = (comps[1].1 >> 4, comps[1].1 & 15);
            let name = if (h0, v0) == (h1, v1) {
                "4:4:4".to_string()
            } else if h0 == 2 * h1 && v0 == v1 {
                "4:2:2".to_string()
            } else if h0 == 2 * h1 && v0 == 2 * v1 {
                "4:2:0".to_string()
            } else if h0 == 4 * h1 && v0 == v1 {
                "4:1:1".to_string()
            } else if h0 == h1 && v0 == 2 * v1 {
                "4:4:0".to_string()
            } else {
                format!("{h0}x{v0} : {h1}x{v1}")
            };
            img.add("Chroma subsampling", name);
        }
        img.add("Compression mode", if *marker == 0xC3 { "Lossless" } else { "Lossy" });
    }
    if let Some((major, minor, units, x, y)) = jfif {
        img.add("JFIF version", format!("{major}.{minor:02}"));
        match units {
            1 => img.add("Density", format!("{x} × {y} dpi")),
            2 => img.add("Density", format!("{x} × {y} dpcm")),
            _ => img.add("Pixel aspect ratio", format!("{x}:{y}")),
        }
    }
    if let Some(exif) = &exif {
        tiff_exif(rep, exif, &mut img);
    }

    icc_chunks.sort_by_key(|c| c.0);
    let profile_bytes: Vec<u8> = icc_chunks.into_iter().flat_map(|c| c.1).collect();
    add_profile(rep, icc::summary(&profile_bytes), None);

    rep.general().set("Format", "JPEG");
    rep.general().add("Format/Info", "Joint Photographic Experts Group");
    // General first, then Image, then the sections tiff_exif pushed; reorder so Image is second.
    let pos = 1.min(rep.sections.len());
    rep.sections.insert(pos, img);
    rep.push(meta);
}

// --- PNG --------------------------------------------------------------------------

pub fn png(file: &mut File, size: u64, rep: &mut Report) {
    let mut img = Section::new("Image");
    let mut meta = Section::new("Metadata");
    let mut hdr: Option<(u32, u32, u8, u8, u8)> = None; // w, h, depth, colour type, interlace
    let mut palette = 0u64;
    let mut idat = 0u64;
    let mut trns = false;
    let mut gamma: Option<f64> = None;
    let mut srgb: Option<u8> = None;
    let mut icc_name: Option<String> = None;
    let mut phys: Option<(u32, u32, u8)> = None;
    let mut cicp: Option<(u8, u8, u8, u8)> = None;
    let mut frames: Option<(u32, u32)> = None;
    let mut hdr_meta = false;
    let mut exif: Option<Vec<u8>> = None;

    let mut off = 8u64;
    let mut guard = 0;
    while off + 12 <= size && guard < 4096 {
        guard += 1;
        let Some(h) = read_at(file, off, 8) else { break };
        let Some(len) = be32(&h, 0).map(|l| l as u64) else { break };
        let typ = h[4..8].to_vec();
        let want = if typ == b"IDAT" { 0 } else { len.min(64 * 1024) as usize };
        let body = if want > 0 { read_at(file, off + 8, want).unwrap_or_default() } else { Vec::new() };

        match typ.as_slice() {
            b"IHDR" if body.len() >= 13 => {
                hdr = Some((be32(&body, 0).unwrap_or(0), be32(&body, 4).unwrap_or(0), body[8], body[9], body[12]));
            }
            b"PLTE" => palette = len / 3,
            b"tRNS" => trns = true,
            b"IDAT" => idat += len,
            b"gAMA" => gamma = be32(&body, 0).map(|g| g as f64 / 100_000.0),
            b"sRGB" => srgb = body.first().copied(),
            b"iCCP" => icc_name = Some(cstr(&body)),
            b"pHYs" if body.len() >= 9 => {
                phys = Some((be32(&body, 0).unwrap_or(0), be32(&body, 4).unwrap_or(0), body[8]));
            }
            b"cICP" if body.len() >= 4 => cicp = Some((body[0], body[1], body[2], body[3])),
            b"mDCV" | b"cLLI" => hdr_meta = true,
            b"acTL" => frames = Some((be32(&body, 0).unwrap_or(0), be32(&body, 4).unwrap_or(0))),
            b"eXIf" => exif = Some(body.clone()),
            b"tEXt" => {
                if let Some(p) = body.iter().position(|&c| c == 0) {
                    let key = cstr(&body[..p]);
                    let val: String = body[p + 1..].iter().map(|&c| c as char).collect();
                    meta.add(&key, val.trim().to_string());
                }
            }
            b"iTXt" => {
                if let Some(p) = body.iter().position(|&c| c == 0) {
                    let key = cstr(&body[..p]);
                    // keyword NUL flag method lang NUL translated NUL text
                    if body.get(p + 1) == Some(&0) {
                        let rest = &body[(p + 3).min(body.len())..];
                        let skip: Vec<usize> = rest.iter().enumerate().filter(|(_, &c)| c == 0).map(|(i, _)| i).take(2).collect();
                        if skip.len() == 2 {
                            meta.add(&key, String::from_utf8_lossy(&rest[skip[1] + 1..]).trim().to_string());
                        }
                    }
                }
            }
            b"tIME" if body.len() >= 7 => {
                meta.add("Modification time", format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                    be16(&body, 0).unwrap_or(0), body[2], body[3], body[4], body[5], body[6]
                ));
            }
            b"IEND" => break,
            _ => {}
        }
        off += 12 + len;
    }

    img.add("Format", "PNG");
    img.add("Format/Info", "Portable Network Graphics");
    if let Some((w, h, depth, ctype, interlace)) = hdr {
        let (space, channels) = match ctype {
            0 => ("Grayscale", 1u32),
            2 => ("RGB", 3),
            3 => ("Indexed", 1),
            4 => ("Grayscale + alpha", 2),
            6 => ("RGB + alpha", 4),
            _ => ("Unknown", 1),
        };
        img.add("Width", format!("{w} pixels"));
        img.add("Height", format!("{h} pixels"));
        img.add("Display aspect ratio", aspect(w, h));
        img.add("Color space", space);
        if ctype == 3 {
            img.add("Bit depth", format!("{depth} bits per pixel (palette of {palette} colors, 8-bit RGB entries)"));
        } else {
            img.add("Bit depth", format!("{depth} bits per channel"));
            img.add("Bits per pixel", (depth as u32 * channels).to_string());
        }
        img.add("Alpha", if ctype == 4 || ctype == 6 || trns { "Yes" } else { "No" });
        img.add("Interlacing", if interlace == 1 { "Adam7" } else { "None" });
        img.add("Compression mode", "Lossless (Deflate)");
        if idat > 0 {
            let raw = (w as u64 * h as u64 * (depth as u64 * channels as u64)).div_ceil(8);
            if raw > 0 {
                img.add("Compression ratio", format!("{:.2}", raw as f64 / idat as f64));
            }
        }
    }
    if let Some((count, plays)) = frames {
        img.add("Animation", format!("APNG, {count} frames, {}", if plays == 0 { "loops forever".to_string() } else { format!("plays {plays} times") }));
    }
    if let Some(g) = gamma {
        img.add("Gamma", format!("{g:.5}"));
    }
    if let Some(i) = srgb {
        img.add("sRGB rendering intent", match i { 0 => "Perceptual", 1 => "Relative colorimetric", 2 => "Saturation", _ => "Absolute colorimetric" });
    }
    if let Some((x, y, unit)) = phys {
        if unit == 1 {
            img.add("Density", format!("{:.0} × {:.0} dpi", x as f64 * 0.0254, y as f64 * 0.0254));
        } else {
            img.add("Pixel aspect ratio", format!("{x}:{y}"));
        }
    }
    if let Some((p, t, m, full)) = cicp {
        let mut sec = Section::new("HDR / color signalling (cICP)");
        color::add_colour(&mut sec, p as u32, t as u32, m as u32, Some(full != 0));
        rep.push(sec);
    }
    if hdr_meta {
        meta.add("HDR static metadata", "present (mDCV / cLLI)");
    }
    if let Some(exif) = &exif {
        tiff_exif(rep, exif, &mut img);
    }
    add_profile(rep, None, icc_name);

    rep.general().set("Format", if frames.is_some() { "APNG" } else { "PNG" });
    rep.sections.insert(1.min(rep.sections.len()), img);
    rep.push(meta);
}

// --- GIF --------------------------------------------------------------------------

pub fn gif(file: &mut File, size: u64, rep: &mut Report) {
    let data = read_at(file, 0, 32 * 1024 * 1024).unwrap_or_default();
    let mut img = Section::new("Image");
    if data.len() < 13 {
        return;
    }
    let version = String::from_utf8_lossy(&data[3..6]).to_string();
    let (w, h) = (le16(&data, 6).unwrap_or(0), le16(&data, 8).unwrap_or(0));
    let packed = data[10];
    let has_gct = packed & 0x80 != 0;
    let colour_res = ((packed >> 4) & 7) + 1;
    let gct_size = if has_gct { 1usize << ((packed & 7) + 1) } else { 0 };

    let mut at = 13 + gct_size * 3;
    let (mut frames, mut delay_cs, mut loops, mut transparent, mut interlaced, mut local) = (0u32, 0u64, None::<u16>, false, false, false);
    let mut comments = Vec::new();
    let mut guard = 0u32;
    while at < data.len() && guard < 200_000 {
        guard += 1;
        match data[at] {
            0x21 => {
                let label = data.get(at + 1).copied().unwrap_or(0);
                let mut p = at + 2;
                if label == 0xF9 && data.len() > p + 5 {
                    delay_cs += le16(&data, p + 2).unwrap_or(0) as u64;
                    if data[p + 1] & 1 == 1 { transparent = true; }
                }
                let first_block = p;
                while p < data.len() {
                    let n = data[p] as usize;
                    if n == 0 { p += 1; break; }
                    if label == 0xFF && p == first_block && data[p + 1..].starts_with(b"NETSCAPE2.0") {
                        if let Some(l) = le16(&data, p + 1 + n + 2) { loops = Some(l); }
                    }
                    if label == 0xFE {
                        comments.push(String::from_utf8_lossy(&data[(p + 1).min(data.len())..(p + 1 + n).min(data.len())]).to_string());
                    }
                    p += 1 + n;
                }
                at = p;
            }
            0x2C => {
                frames += 1;
                let flags = data.get(at + 9).copied().unwrap_or(0);
                if flags & 0x80 != 0 { local = true; }
                if flags & 0x40 != 0 { interlaced = true; }
                let lct = if flags & 0x80 != 0 { 3usize << ((flags & 7) + 1) } else { 0 };
                let mut p = at + 10 + lct + 1; // + LZW minimum code size
                while p < data.len() {
                    let n = data[p] as usize;
                    p += 1;
                    if n == 0 { break; }
                    p += n;
                }
                at = p;
            }
            0x3B => break,
            _ => at += 1,
        }
    }

    img.add("Format", "GIF");
    img.add("Format version", version);
    img.add("Width", format!("{w} pixels"));
    img.add("Height", format!("{h} pixels"));
    img.add("Display aspect ratio", aspect(w as u32, h as u32));
    img.add("Bit depth", format!("{colour_res} bits per color channel, 8 bits per pixel index (palette of {gct_size} colors)"));
    img.add("Color space", "Indexed RGB");
    img.add("Alpha", if transparent { "Yes (1-bit transparency)" } else { "No" });
    img.add("Local color tables", if local { "Yes" } else { "No" });
    img.add("Interlacing", if interlaced { "Yes" } else { "No" });
    img.add("Frame count", if (data.len() as u64) < size { format!("{frames}+ (scan stopped at 32 MiB)") } else { frames.to_string() });
    if frames > 1 {
        img.add("Animation duration", duration(delay_cs as f64 / 100.0));
        img.add("Loop count", match loops { Some(0) => "Forever".to_string(), Some(n) => n.to_string(), None => "Once".to_string() });
    }
    img.add("Compression mode", "Lossless (LZW)");
    rep.general().set("Format", if frames > 1 { "GIF (animated)" } else { "GIF" });
    rep.sections.insert(1.min(rep.sections.len()), img);
    let mut meta = Section::new("Metadata");
    for c in comments {
        meta.add("Comment", c);
    }
    rep.push(meta);
}

// --- WebP -------------------------------------------------------------------------

pub fn webp(file: &mut File, size: u64, rep: &mut Report) {
    let mut img = Section::new("Image");
    let mut off = 12u64;
    let (mut w, mut h) = (0u32, 0u32);
    let (mut lossless, mut alpha, mut animated, mut has_icc, mut has_exif, mut has_xmp) = (false, false, false, false, false, false);
    let (mut frames, mut total_ms, mut loops) = (0u32, 0u64, 0u16);
    let mut guard = 0;
    let mut kind = "";
    let mut icc_bytes: Vec<u8> = Vec::new();
    let mut exif: Option<Vec<u8>> = None;

    while off + 8 <= size && guard < 100_000 {
        guard += 1;
        let Some(h8) = read_at(file, off, 8) else { break };
        let len = le32(&h8, 4).unwrap_or(0) as u64;
        let tag = h8[0..4].to_vec();
        let want = len.min(if tag == b"ICCP" || tag == b"EXIF" { 1 << 20 } else { 32 }) as usize;
        let body = read_at(file, off + 8, want).unwrap_or_default();
        match tag.as_slice() {
            b"VP8X" if body.len() >= 10 => {
                let f = body[0];
                has_icc = f & 0x20 != 0;
                alpha = f & 0x10 != 0;
                has_exif = f & 0x08 != 0;
                has_xmp = f & 0x04 != 0;
                animated = f & 0x02 != 0;
                w = (body[4] as u32 | (body[5] as u32) << 8 | (body[6] as u32) << 16) + 1;
                h = (body[7] as u32 | (body[8] as u32) << 8 | (body[9] as u32) << 16) + 1;
            }
            b"VP8 " if body.len() >= 10 => {
                kind = "lossy";
                if w == 0 {
                    w = (le16(&body, 6).unwrap_or(0) & 0x3FFF) as u32;
                    h = (le16(&body, 8).unwrap_or(0) & 0x3FFF) as u32;
                }
            }
            b"VP8L" if body.len() >= 5 => {
                kind = "lossless";
                lossless = true;
                let bits = le32(&body, 1).unwrap_or(0);
                if w == 0 {
                    w = (bits & 0x3FFF) + 1;
                    h = ((bits >> 14) & 0x3FFF) + 1;
                }
                if (bits >> 28) & 1 == 1 { alpha = true; }
            }
            b"ANIM" if body.len() >= 6 => loops = le16(&body, 4).unwrap_or(0),
            b"ANMF" if body.len() >= 16 => {
                frames += 1;
                total_ms += (body[12] as u64) | (body[13] as u64) << 8 | (body[14] as u64) << 16;
            }
            b"ICCP" => icc_bytes = body.clone(),
            b"EXIF" => exif = Some(body.clone()),
            b"ALPH" => alpha = true,
            _ => {}
        }
        off += 8 + len + (len & 1);
    }

    img.add("Format", "WebP");
    img.add("Format profile", if animated { "Animated" } else if lossless { "Lossless" } else if kind == "lossy" { "Lossy" } else { "Extended" });
    img.add("Width", format!("{w} pixels"));
    img.add("Height", format!("{h} pixels"));
    img.add("Display aspect ratio", aspect(w, h));
    img.add("Bit depth", "8 bits per channel");
    img.add("Color space", "RGB");
    img.add("Alpha", if alpha { "Yes" } else { "No" });
    img.add("Compression mode", if lossless { "Lossless" } else { "Lossy" });
    if animated {
        img.add("Frame count", frames.to_string());
        img.add("Animation duration", duration(total_ms as f64 / 1000.0));
        img.add("Loop count", if loops == 0 { "Forever".to_string() } else { loops.to_string() });
    }
    if has_exif { if let Some(e) = &exif { tiff_exif(rep, e, &mut img); } }
    let mut meta = Section::new("Metadata");
    if has_xmp { meta.add("XMP", "present"); }
    let profile = if has_icc { icc::summary(&icc_bytes) } else { None };
    add_profile(rep, profile, None);
    rep.general().set("Format", if animated { "WebP (animated)" } else { "WebP" });
    rep.sections.insert(1.min(rep.sections.len()), img);
    rep.push(meta);
}

// --- BMP / ICO --------------------------------------------------------------------

pub fn bmp(b: &[u8], _size: u64, rep: &mut Report) {
    let mut img = Section::new("Image");
    let dib = le32(b, 14).unwrap_or(0);
    img.add("Format", "BMP");
    img.add("Format profile", match dib {
        12 => "OS/2 (BITMAPCOREHEADER)",
        40 => "Windows V3 (BITMAPINFOHEADER)",
        52 | 56 => "Windows V3 extended",
        108 => "Windows V4",
        124 => "Windows V5",
        _ => "Other",
    });
    if dib == 12 {
        img.add("Width", format!("{} pixels", le16(b, 18).unwrap_or(0)));
        img.add("Height", format!("{} pixels", le16(b, 20).unwrap_or(0)));
        img.add("Bit depth", format!("{} bits per pixel", le16(b, 24).unwrap_or(0)));
    } else {
        let w = le32(b, 18).unwrap_or(0) as i32;
        let h = le32(b, 22).unwrap_or(0) as i32;
        let bpp = le16(b, 28).unwrap_or(0);
        img.add("Width", format!("{} pixels", w.abs()));
        img.add("Height", format!("{} pixels", h.abs()));
        img.add("Display aspect ratio", aspect(w.unsigned_abs(), h.unsigned_abs()));
        img.add("Scan order", if h < 0 { "Top-down" } else { "Bottom-up" });
        img.add("Bit depth", format!("{bpp} bits per pixel"));
        img.add("Color space", match bpp {
            1 | 4 | 8 => "Indexed",
            16 | 24 => "RGB",
            32 => "RGB (+ alpha if the mask allows)",
            _ => "Unknown",
        });
        let comp = le32(b, 30).unwrap_or(0);
        img.add("Compression", match comp {
            0 => "None", 1 => "RLE 8-bit", 2 => "RLE 4-bit", 3 => "Bit fields",
            4 => "JPEG", 5 => "PNG", 6 => "Bit fields with alpha", _ => "Other",
        });
        if let (Some(x), Some(y)) = (le32(b, 38), le32(b, 42)) {
            if x > 0 && y > 0 {
                img.add("Density", format!("{:.0} × {:.0} dpi", x as f64 * 0.0254, y as f64 * 0.0254));
            }
        }
        if let Some(c) = le32(b, 46) {
            if c > 0 { img.add("Palette colors", c.to_string()); }
        }
    }
    rep.general().set("Format", "BMP");
    rep.sections.insert(1.min(rep.sections.len()), img);
}

pub fn ico(b: &[u8], rep: &mut Report) {
    let mut img = Section::new("Image");
    let kind = if le16(b, 2) == Some(2) { "CUR (cursor)" } else { "ICO (icon)" };
    let count = le16(b, 4).unwrap_or(0) as usize;
    img.add("Format", kind);
    img.add("Images in file", count.to_string());
    for i in 0..count.min(32) {
        let e = 6 + i * 16;
        let (Some(&w), Some(&h)) = (b.get(e), b.get(e + 1)) else { break };
        let w = if w == 0 { 256 } else { w as u32 };
        let h = if h == 0 { 256 } else { h as u32 };
        let bpp = le16(b, e + 6).unwrap_or(0);
        let bytes_len = le32(b, e + 8).unwrap_or(0);
        let off = le32(b, e + 12).unwrap_or(0) as usize;
        let png = b.get(off..off + 4) == Some(&[0x89, b'P', b'N', b'G'][..]);
        img.add(&format!("Image {}", i + 1), format!("{w} × {h}, {bpp} bits per pixel, {}{}", human_size(bytes_len as u64), if png { ", PNG-compressed" } else { "" }));
    }
    rep.general().set("Format", "ICO");
    rep.sections.insert(1.min(rep.sections.len()), img);
}

// --- TIFF / RAW -------------------------------------------------------------------

pub fn tiff_file(file: &mut File, size: u64, ext: &str, rep: &mut Report) {
    let data = read_at(file, 0, 16 * 1024 * 1024).unwrap_or_default();
    let mut img = Section::new("Image");
    let raw = matches!(ext, "dng" | "cr2" | "nef" | "nrw" | "arw" | "srf" | "sr2" | "orf" | "rw2" | "pef" | "srw" | "3fr" | "erf" | "kdc" | "mrw" | "x3f" | "iiq" | "rwl" | "dcr" | "k25" | "mef" | "mos" | "gpr" | "fff" | "raf");
    img.add("Format", if raw { "Camera RAW (TIFF-based)" } else { "TIFF" });
    match tiff::read(&data, rep) {
        Some(s) => {
            if let (Some(w), Some(h)) = (s.width, s.height) {
                img.add("Width", format!("{w} pixels"));
                img.add("Height", format!("{h} pixels"));
                img.add("Display aspect ratio", aspect(w, h));
            }
            if !s.bits.is_empty() {
                let all_same = s.bits.iter().all(|&b| b == s.bits[0]);
                let float = s.sample_format == Some(3);
                img.add("Bit depth", if all_same {
                    format!("{} bits per channel{}", s.bits[0], if float { " (floating point)" } else { "" })
                } else {
                    format!("{} bits", s.bits.iter().map(|b| b.to_string()).collect::<Vec<_>>().join(" + "))
                });
                img.add("Bits per pixel", s.bits.iter().map(|&b| b as u32).sum::<u32>().to_string());
            }
            if let Some(p) = s.photometric { img.add("Color space", tiff::photometric_name(p)); }
            if let Some(n) = s.samples { img.add("Samples per pixel", n.to_string()); }
            if let Some(c) = s.compression { img.add("Compression", tiff::compression_name(c)); }
            if let Some(p) = s.planar { img.add("Planar configuration", if p == 2 { "Planar" } else { "Chunky" }); }
            if s.pages > 1 { img.add("Pages / images", s.pages.to_string()); }
            if raw { img.add("Note", "IFD 0 is usually the embedded preview; the sensor data is in a sub-IFD"); }
        }
        None => img.add("Note", "The TIFF structure could not be read (BigTIFF or damaged)"),
    }
    let _ = size;
    rep.general().set("Format", if raw { "Camera RAW" } else { "TIFF" });
    rep.sections.insert(1.min(rep.sections.len()), img);
}

// --- JPEG XL / JPEG 2000 / SVG ------------------------------------------------------

/// LSB-first bit reader for the JPEG XL header.
struct Bits<'a> { b: &'a [u8], pos: usize }
impl<'a> Bits<'a> {
    fn u(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for i in 0..n {
            let byte = *self.b.get((self.pos + i) / 8)?;
            v |= (((byte >> ((self.pos + i) % 8)) & 1) as u32) << i;
        }
        self.pos += n;
        Some(v)
    }
    /// U32 with four bit-length choices (all offset +1 as in SizeHeader).
    fn size(&mut self) -> Option<u32> {
        let sel = self.u(2)?;
        let bits = [9, 13, 18, 30][sel as usize];
        Some(self.u(bits)? + 1)
    }
}

pub fn jxl(file: &mut File, size: u64, rep: &mut Report) {
    let mut img = Section::new("Image");
    let head = read_at(file, 0, 4096).unwrap_or_default();
    let container = head.starts_with(&[0, 0, 0, 0x0C, b'J', b'X', b'L', b' ']);
    img.add("Format", "JPEG XL");
    img.add("Container", if container { "ISO BMFF (boxes)" } else { "Bare codestream" });
    // Find the codestream signature FF 0A.
    let start = if container {
        head.windows(2).position(|w| w == [0xFF, 0x0A])
    } else {
        Some(0)
    };
    if let Some(s) = start {
        let mut r = Bits { b: &head[s + 2..], pos: 0 };
        let parsed = (|| -> Option<(u32, u32, Option<u32>, bool)> {
            let small = r.u(1)? == 1;
            let (h, ratio, w);
            if small {
                h = (r.u(5)? + 1) * 8;
                ratio = r.u(3)?;
                w = if ratio == 0 { Some((r.u(5)? + 1) * 8) } else { None };
            } else {
                h = r.size()?;
                ratio = r.u(3)?;
                w = if ratio == 0 { Some(r.size()?) } else { None };
            }
            let width = w.unwrap_or_else(|| match ratio {
                1 => h, 2 => h * 12 / 10, 3 => h * 4 / 3, 4 => h * 3 / 2,
                5 => h * 16 / 9, 6 => h * 5 / 4, _ => h * 2,
            });
            // ImageMetadata
            let all_default = r.u(1)? == 1;
            if all_default {
                return Some((width, h, Some(8), false));
            }
            let extra = r.u(1)? == 1;
            if extra {
                return Some((width, h, None, false)); // orientation / preview / animation: depth not read
            }
            let float = r.u(1)? == 1;
            let depth = if float {
                match r.u(2)? { 0 => 32, 1 => 16, 2 => 24, _ => r.u(6)? + 1 }
            } else {
                match r.u(2)? { 0 => 8, 1 => 10, 2 => 12, _ => r.u(6)? + 1 }
            };
            Some((width, h, Some(depth), float))
        })();
        if let Some((w, h, depth, float)) = parsed {
            img.add("Width", format!("{w} pixels"));
            img.add("Height", format!("{h} pixels"));
            img.add("Display aspect ratio", aspect(w, h));
            match depth {
                Some(d) => img.add("Bit depth", format!("{d} bits per channel{}", if float { " (floating point)" } else { "" })),
                None => img.add("Bit depth", "not read (file has animation, preview or orientation fields)"),
            }
        }
    }
    let _ = size;
    rep.general().set("Format", "JPEG XL");
    rep.sections.insert(1.min(rep.sections.len()), img);
}

pub fn jp2(file: &mut File, size: u64, rep: &mut Report) {
    let mut img = Section::new("Image");
    img.add("Format", "JPEG 2000");
    let head = read_at(file, 0, 64 * 1024).unwrap_or_default();
    // Box walk for jp2h/ihdr/colr.
    let mut at = 0usize;
    let mut guard = 0;
    while at + 8 <= head.len() && guard < 50 {
        guard += 1;
        let len = be32(&head, at).unwrap_or(0) as usize;
        let typ = &head[at + 4..at + 8];
        let end = if len < 8 { head.len() } else { (at + len).min(head.len()) };
        if typ == b"jp2h" {
            let mut p = at + 8;
            while p + 8 <= end {
                let l = be32(&head, p).unwrap_or(0) as usize;
                if l < 8 { break; }
                match &head[p + 4..p + 8] {
                    b"ihdr" if p + 22 <= head.len() => {
                        let h = be32(&head, p + 8).unwrap_or(0);
                        let w = be32(&head, p + 12).unwrap_or(0);
                        let nc = be16(&head, p + 16).unwrap_or(0);
                        let bpc = head[p + 18];
                        img.add("Width", format!("{w} pixels"));
                        img.add("Height", format!("{h} pixels"));
                        img.add("Display aspect ratio", aspect(w, h));
                        img.add("Components", nc.to_string());
                        if bpc != 0xFF {
                            img.add("Bit depth", format!("{} bits per channel{}", (bpc & 0x7F) + 1, if bpc & 0x80 != 0 { " (signed)" } else { "" }));
                        } else {
                            img.add("Bit depth", "varies per component");
                        }
                    }
                    b"colr" if p + 15 <= head.len() => {
                        match head[p + 8] {
                            1 => img.add("Color space", match be32(&head, p + 11).unwrap_or(0) { 16 => "sRGB", 17 => "Grayscale", 18 => "sYCC", 12 => "CMYK", _ => "Other" }),
                            2 => img.add("Color space", "Restricted ICC profile"),
                            _ => {}
                        }
                    }
                    _ => {}
                }
                p += l;
            }
        }
        if len < 8 { break; }
        at += len;
    }
    let _ = size;
    rep.general().set("Format", "JPEG 2000");
    rep.sections.insert(1.min(rep.sections.len()), img);
}

pub fn svg(head: &[u8], rep: &mut Report) {
    let text = String::from_utf8_lossy(&head[..head.len().min(64 * 1024)]).to_string();
    let mut img = Section::new("Image");
    img.add("Format", "SVG");
    img.add("Format/Info", "Scalable Vector Graphics (XML)");
    if let Some(start) = text.find("<svg") {
        let tag_end = text[start..].find('>').map(|e| start + e).unwrap_or(text.len());
        let tag = &text[start..tag_end];
        let attr = |name: &str| -> Option<String> {
            let key = format!("{name}=");
            let at = tag.find(&key)?;
            let rest = &tag[at + key.len()..];
            let quote = rest.chars().next()?;
            let inner = &rest[1..];
            Some(inner[..inner.find(quote)?].to_string())
        };
        img.add("Width", attr("width").unwrap_or_else(|| "not set".to_string()));
        img.add("Height", attr("height").unwrap_or_else(|| "not set".to_string()));
        img.add("viewBox", attr("viewBox").unwrap_or_else(|| "not set".to_string()));
        img.add("SVG version", attr("version").unwrap_or_default());
        img.add("Elements (first 64 KiB)", text.matches('<').count().to_string());
        img.add("Contains script", if text.contains("<script") { "Yes" } else { "No" });
    }
    img.add("Bit depth", "Not applicable (vector)");
    rep.general().set("Format", "SVG");
    rep.sections.insert(1.min(rep.sections.len()), img);
}
