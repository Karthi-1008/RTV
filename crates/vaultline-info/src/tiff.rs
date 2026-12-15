//! TIFF structure and EXIF/GPS tags. Used for TIFF and camera RAW files and for the
//! EXIF block inside JPEG, PNG, WebP and HEIF.

use crate::bytes::cstr;
use crate::{Report, Section};

pub struct Summary {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bits: Vec<u16>,
    pub compression: Option<u16>,
    pub photometric: Option<u16>,
    pub samples: Option<u16>,
    pub planar: Option<u16>,
    pub sample_format: Option<u16>,
    pub pages: usize,
    pub orientation: Option<u16>,
}

struct Tiff<'a> {
    b: &'a [u8],
    le: bool,
}

#[derive(Clone, Copy)]
struct Entry {
    tag: u16,
    typ: u16,
    count: u32,
    /// Offset (in the buffer) of the first value byte.
    at: usize,
}

impl<'a> Tiff<'a> {
    fn u16(&self, o: usize) -> Option<u16> {
        let s: [u8; 2] = self.b.get(o..o + 2)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(s) } else { u16::from_be_bytes(s) })
    }
    fn u32(&self, o: usize) -> Option<u32> {
        let s: [u8; 4] = self.b.get(o..o + 4)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(s) } else { u32::from_be_bytes(s) })
    }

    fn type_size(typ: u16) -> usize {
        match typ {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        }
    }

    /// Entries of the IFD at `off`, and the offset of the next IFD (0 = none).
    fn ifd(&self, off: usize) -> Option<(Vec<Entry>, usize)> {
        let n = self.u16(off)? as usize;
        if n > 2000 {
            return None;
        }
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let e = off + 2 + i * 12;
            let tag = self.u16(e)?;
            let typ = self.u16(e + 2)?;
            let count = self.u32(e + 4)?;
            let size = Self::type_size(typ).checked_mul(count as usize)?;
            let at = if size <= 4 { e + 8 } else { self.u32(e + 8)? as usize };
            out.push(Entry { tag, typ, count, at });
        }
        let next = self.u32(off + 2 + n * 12).unwrap_or(0) as usize;
        Some((out, next))
    }

    fn find(entries: &[Entry], tag: u16) -> Option<Entry> {
        entries.iter().copied().find(|e| e.tag == tag)
    }

    fn uint(&self, e: Entry) -> Option<u32> {
        match e.typ {
            1 | 7 => self.b.get(e.at).map(|&v| v as u32),
            3 => self.u16(e.at).map(|v| v as u32),
            _ => self.u32(e.at),
        }
    }

    fn uints(&self, e: Entry) -> Vec<u16> {
        (0..e.count.min(16) as usize)
            .filter_map(|i| match e.typ {
                1 => self.b.get(e.at + i).map(|&v| v as u16),
                _ => self.u16(e.at + i * 2),
            })
            .collect()
    }

    fn ascii(&self, e: Entry) -> String {
        let end = (e.at + e.count as usize).min(self.b.len());
        self.b.get(e.at..end).map(cstr).unwrap_or_default().trim().to_string()
    }

    fn rational(&self, e: Entry, i: usize) -> Option<f64> {
        let o = e.at + i * 8;
        let (n, d) = (self.u32(o)?, self.u32(o + 4)?);
        if d == 0 {
            return None;
        }
        if e.typ == 10 {
            Some(n as i32 as f64 / d as i32 as f64)
        } else {
            Some(n as f64 / d as f64)
        }
    }
}

fn exif_date(s: &str) -> String {
    // "2024:03:15 13:30:00" -> "2024-03-15 13:30:00"
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        out.push(if (i == 4 || i == 7) && c == ':' { '-' } else { c });
    }
    out
}

fn orientation_name(v: u16) -> &'static str {
    match v {
        1 => "Normal",
        2 => "Mirrored horizontally",
        3 => "Rotated 180°",
        4 => "Mirrored vertically",
        5 => "Mirrored, rotated 90° counter-clockwise",
        6 => "Rotated 90° clockwise",
        7 => "Mirrored, rotated 90° clockwise",
        8 => "Rotated 90° counter-clockwise",
        _ => "Unknown",
    }
}

fn exposure_time(v: f64) -> String {
    if v <= 0.0 {
        return String::new();
    }
    if v >= 1.0 {
        format!("{v:.1} s")
    } else {
        format!("1/{} s", (1.0 / v).round() as u64)
    }
}

/// Parses the TIFF structure in `b` and adds Camera / Capture / GPS / Software
/// sections to the report. Returns the image-layout summary for the caller.
pub fn read(b: &[u8], rep: &mut Report) -> Option<Summary> {
    let le = match b.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let t = Tiff { b, le };
    if t.u16(2)? != 42 {
        return None; // BigTIFF (43) is not parsed
    }
    let first = t.u32(4)? as usize;

    let mut summary = Summary {
        width: None, height: None, bits: vec![], compression: None, photometric: None,
        samples: None, planar: None, sample_format: None, pages: 0, orientation: None,
    };

    // Count pages (IFD chain), read the first IFD fully.
    let mut next = first;
    let mut ifd0: Vec<Entry> = Vec::new();
    let mut guard = 0;
    while next != 0 && guard < 1000 {
        let Some((entries, following)) = t.ifd(next) else { break };
        if guard == 0 {
            ifd0 = entries;
        }
        guard += 1;
        summary.pages += 1;
        next = following;
    }
    if ifd0.is_empty() {
        return None;
    }

    summary.width = Tiff::find(&ifd0, 0x0100).and_then(|e| t.uint(e));
    summary.height = Tiff::find(&ifd0, 0x0101).and_then(|e| t.uint(e));
    summary.bits = Tiff::find(&ifd0, 0x0102).map(|e| t.uints(e)).unwrap_or_default();
    summary.compression = Tiff::find(&ifd0, 0x0103).and_then(|e| t.uint(e)).map(|v| v as u16);
    summary.photometric = Tiff::find(&ifd0, 0x0106).and_then(|e| t.uint(e)).map(|v| v as u16);
    summary.samples = Tiff::find(&ifd0, 0x0115).and_then(|e| t.uint(e)).map(|v| v as u16);
    summary.planar = Tiff::find(&ifd0, 0x011C).and_then(|e| t.uint(e)).map(|v| v as u16);
    summary.sample_format = Tiff::find(&ifd0, 0x0153).and_then(|e| t.uint(e)).map(|v| v as u16);
    summary.orientation = Tiff::find(&ifd0, 0x0112).and_then(|e| t.uint(e)).map(|v| v as u16);

    let text = |tag: u16| Tiff::find(&ifd0, tag).map(|e| t.ascii(e)).filter(|s| !s.is_empty());

    let mut camera = Section::new("Camera");
    camera.add("Make", text(0x010F).unwrap_or_default());
    camera.add("Model", text(0x0110).unwrap_or_default());
    camera.add("Software", text(0x0131).unwrap_or_default());
    camera.add("Artist", text(0x013B).unwrap_or_default());
    camera.add("Copyright", text(0x8298).unwrap_or_default());
    if let Some(o) = summary.orientation {
        camera.add("Orientation", orientation_name(o));
    }
    if let Some(date) = text(0x0132) {
        camera.add("Last modified (EXIF)", exif_date(&date));
    }
    if let Some(e) = Tiff::find(&ifd0, 0x011A) {
        if let Some(x) = t.rational(e, 0) {
            let unit = Tiff::find(&ifd0, 0x0128).and_then(|u| t.uint(u)).unwrap_or(2);
            camera.add("Resolution", format!("{x:.0} per {}", if unit == 3 { "cm" } else { "inch" }));
        }
    }

    let mut capture = Section::new("Capture");
    let mut gps = Section::new("GPS");

    if let Some(exif_off) = Tiff::find(&ifd0, 0x8769).and_then(|e| t.uint(e)) {
        if let Some((ex, _)) = t.ifd(exif_off as usize) {
            let etext = |tag: u16| Tiff::find(&ex, tag).map(|e| t.ascii(e)).filter(|s| !s.is_empty());
            let euint = |tag: u16| Tiff::find(&ex, tag).and_then(|e| t.uint(e));
            let erat = |tag: u16| Tiff::find(&ex, tag).and_then(|e| t.rational(e, 0));

            if let Some(date) = etext(0x9003) {
                capture.add("Date taken", exif_date(&date));
            }
            if let Some(date) = etext(0x9004) {
                capture.add("Date digitized", exif_date(&date));
            }
            if let Some(v) = erat(0x829A) {
                capture.add("Exposure time", exposure_time(v));
            }
            if let Some(v) = erat(0x829D) {
                capture.add("Aperture", format!("f/{v:.1}"));
            }
            if let Some(v) = euint(0x8827) {
                capture.add("ISO", v.to_string());
            }
            if let Some(v) = erat(0x920A) {
                capture.add("Focal length", format!("{v:.1} mm"));
            }
            if let Some(v) = euint(0xA405) {
                capture.add("Focal length (35 mm equivalent)", format!("{v} mm"));
            }
            if let Some(v) = erat(0x9204) {
                capture.add("Exposure bias", format!("{v:+.1} EV"));
            }
            if let Some(v) = euint(0x8822) {
                capture.add("Exposure program", match v {
                    1 => "Manual", 2 => "Program", 3 => "Aperture priority", 4 => "Shutter priority",
                    5 => "Creative", 6 => "Action", 7 => "Portrait", 8 => "Landscape", _ => "Not defined",
                });
            }
            if let Some(v) = euint(0x9207) {
                capture.add("Metering mode", match v {
                    1 => "Average", 2 => "Center-weighted", 3 => "Spot", 4 => "Multi-spot",
                    5 => "Pattern", 6 => "Partial", _ => "Unknown",
                });
            }
            if let Some(v) = euint(0x9209) {
                capture.add("Flash", if v & 1 == 1 { "Fired" } else { "Did not fire" });
            }
            if let Some(v) = euint(0xA403) {
                capture.add("White balance", if v == 0 { "Auto" } else { "Manual" });
            }
            if let Some(v) = euint(0xA402) {
                capture.add("Exposure mode", match v { 0 => "Auto", 1 => "Manual", 2 => "Auto bracket", _ => "Unknown" });
            }
            if let Some(v) = euint(0xA406) {
                capture.add("Scene type", match v { 0 => "Standard", 1 => "Landscape", 2 => "Portrait", 3 => "Night", _ => "Unknown" });
            }
            if let Some(v) = euint(0xA001) {
                capture.add("EXIF color space", match v { 1 => "sRGB", 0xFFFF => "Uncalibrated (often Adobe RGB / Display P3)", _ => "Unknown" });
            }
            camera.add("Lens", etext(0xA434).unwrap_or_default());
            camera.add("Lens make", etext(0xA433).unwrap_or_default());
            camera.add("Body serial", etext(0xA431).unwrap_or_default());
            if let (Some(w), Some(h)) = (euint(0xA002), euint(0xA003)) {
                capture.add("EXIF pixel size", format!("{w} × {h}"));
            }
        }
    }

    if let Some(gps_off) = Tiff::find(&ifd0, 0x8825).and_then(|e| t.uint(e)) {
        if let Some((g, _)) = t.ifd(gps_off as usize) {
            let dms = |tag: u16| -> Option<f64> {
                let e = Tiff::find(&g, tag)?;
                Some(t.rational(e, 0)? + t.rational(e, 1)? / 60.0 + t.rational(e, 2)? / 3600.0)
            };
            let reference = |tag: u16| Tiff::find(&g, tag).map(|e| t.ascii(e)).unwrap_or_default();
            if let (Some(mut lat), Some(mut lon)) = (dms(0x0002), dms(0x0004)) {
                if reference(0x0001).starts_with('S') { lat = -lat; }
                if reference(0x0003).starts_with('W') { lon = -lon; }
                gps.add("Position", format!("{lat:.6}, {lon:.6}"));
            }
            if let Some(e) = Tiff::find(&g, 0x0006) {
                if let Some(alt) = t.rational(e, 0) {
                    let below = Tiff::find(&g, 0x0005).and_then(|r| t.uint(r)) == Some(1);
                    gps.add("Altitude", format!("{:.1} m", if below { -alt } else { alt }));
                }
            }
        }
    }

    rep.push(camera);
    rep.push(capture);
    rep.push(gps);
    Some(summary)
}

pub fn compression_name(v: u16) -> String {
    match v {
        1 => "None", 2 => "CCITT RLE", 3 => "CCITT Group 3", 4 => "CCITT Group 4", 5 => "LZW",
        6 => "JPEG (old)", 7 => "JPEG", 8 | 32946 => "Deflate", 32773 => "PackBits",
        34712 => "JPEG 2000", 34892 => "Lossy JPEG (DNG)", 52546 => "JPEG XL",
        n => return format!("Code {n}"),
    }
    .to_string()
}

pub fn photometric_name(v: u16) -> String {
    match v {
        0 => "Grayscale (white is zero)", 1 => "Grayscale", 2 => "RGB", 3 => "Indexed (palette)",
        4 => "Transparency mask", 5 => "CMYK", 6 => "YCbCr", 8 => "CIE L*a*b*",
        32803 => "Raw (color filter array)", 34892 => "Linear raw",
        n => return format!("Code {n}"),
    }
    .to_string()
}
