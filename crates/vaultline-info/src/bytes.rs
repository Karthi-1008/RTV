//! Small byte-reading and formatting helpers shared by every parser.
//! Every reader returns `Option`: a short or damaged file ends a parse, never a panic.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

const MAX_READ: usize = 64 * 1024 * 1024;

pub fn be16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
pub fn be32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
pub fn be64(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(o..o + 8)?.try_into().ok()?))
}
pub fn le16(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
pub fn le32(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
pub fn le64(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Reads up to `n` bytes at `off` (fewer at end of file).
pub fn read_at(file: &mut File, off: u64, n: usize) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(off)).ok()?;
    let n = n.min(MAX_READ);
    let mut buf = vec![0u8; n];
    let mut got = 0usize;
    while got < n {
        match file.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(k) => got += k,
            Err(_) => return None,
        }
    }
    buf.truncate(got);
    Some(buf)
}

pub fn fourcc(b: &[u8]) -> String {
    b.iter()
        .take(4)
        .map(|&c| if (32..127).contains(&c) { c as char } else { '?' })
        .collect()
}

/// Latin-1 text up to the first NUL.
pub fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    b[..end].iter().map(|&c| c as char).collect()
}

pub fn utf8_lossy_trim(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).trim().to_string()
}

pub fn utf16(b: &[u8], big_endian: bool) -> String {
    let units: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| if big_endian { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

pub fn hex(b: &[u8], max: usize) -> String {
    b.iter().take(max).map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(" ")
}

pub fn human_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.2} {}", UNITS[u]) }
}

/// `12 345 678` — digit groups, so exact byte counts stay readable.
pub fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// `1 h 23 min 4 s 250 ms`.
pub fn duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "unknown".to_string();
    }
    let total_ms = (seconds * 1000.0).round() as u64;
    let (h, m, s, ms) = (total_ms / 3_600_000, (total_ms / 60_000) % 60, (total_ms / 1000) % 60, total_ms % 1000);
    let mut parts = Vec::new();
    if h > 0 { parts.push(format!("{h} h")); }
    if m > 0 { parts.push(format!("{m} min")); }
    if s > 0 { parts.push(format!("{s} s")); }
    if ms > 0 && h == 0 { parts.push(format!("{ms} ms")); }
    if parts.is_empty() { "0 ms".to_string() } else { parts.join(" ") }
}

pub fn bitrate(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return "unknown".to_string();
    }
    if bps >= 1_000_000.0 {
        format!("{:.0} kb/s ({:.2} Mb/s)", bps / 1000.0, bps / 1_000_000.0)
    } else if bps >= 1000.0 {
        format!("{:.0} kb/s", bps / 1000.0)
    } else {
        format!("{bps:.0} b/s")
    }
}

pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Unix seconds as `YYYY-MM-DD HH:MM:SS UTC`.
pub fn unix_date(secs: i64) -> String {
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", t / 3600, (t / 60) % 60, t % 60)
}

/// Seconds since 1904-01-01 (QuickTime / MP4 clocks). Zero means "not set".
pub fn mac_date(secs: u64) -> Option<String> {
    if secs == 0 {
        return None;
    }
    Some(unix_date(secs as i64 - 2_082_844_800))
}

pub fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// `1920x1080` -> `16:9` (only for the common shapes; otherwise a decimal ratio).
pub fn aspect(w: u32, h: u32) -> String {
    if w == 0 || h == 0 {
        return "unknown".to_string();
    }
    let g = gcd(w as u64, h as u64);
    let (rw, rh) = (w as u64 / g, h as u64 / g);
    if rw <= 32 && rh <= 32 {
        format!("{rw}:{rh}")
    } else {
        format!("{:.3}:1", w as f64 / h as f64)
    }
}
