//! ICC profile header and description.

use crate::bytes::{be32, utf16};

pub struct Profile {
    pub name: String,
    pub version: String,
    pub class: String,
    pub space: String,
    pub pcs: String,
}

fn sig(b: &[u8], o: usize) -> String {
    b.get(o..o + 4)
        .map(|s| s.iter().map(|&c| c as char).collect::<String>().trim().to_string())
        .unwrap_or_default()
}

pub fn summary(b: &[u8]) -> Option<Profile> {
    if b.len() < 132 || b.get(36..40)? != b"acsp" {
        return None;
    }
    let version = format!("{}.{}", b[8], b[9] >> 4);
    let class = match sig(b, 12).as_str() {
        "mntr" => "Display".to_string(),
        "scnr" => "Input (scanner/camera)".to_string(),
        "prtr" => "Output (printer)".to_string(),
        "spac" => "Color space conversion".to_string(),
        "abst" => "Abstract".to_string(),
        "link" => "Device link".to_string(),
        other => other.to_string(),
    };
    let space = sig(b, 16);
    let pcs = sig(b, 20);

    let count = be32(b, 128)? as usize;
    let mut name = String::new();
    for i in 0..count.min(200) {
        let e = 132 + i * 12;
        if b.get(e..e + 4)? == b"desc" {
            let off = be32(b, e + 4)? as usize;
            let len = be32(b, e + 8)? as usize;
            let tag = b.get(off..(off + len).min(b.len()))?;
            name = match tag.get(0..4)? {
                b"desc" => {
                    let n = be32(tag, 8)? as usize;
                    String::from_utf8_lossy(tag.get(12..12 + n.saturating_sub(1))?).into_owned()
                }
                b"mluc" => {
                    // first record: lang(2) country(2) length(4) offset(4), UTF-16BE
                    let rec_len = be32(tag, 20)? as usize;
                    let rec_off = be32(tag, 24)? as usize;
                    utf16(tag.get(rec_off..rec_off + rec_len)?, true)
                }
                _ => String::new(),
            };
            break;
        }
    }
    Some(Profile { name, version, class, space, pcs })
}
