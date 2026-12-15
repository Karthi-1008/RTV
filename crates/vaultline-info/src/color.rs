//! Names for the colour code points used by H.264/HEVC/AV1/VP9, Matroska,
//! HEIF/AVIF `nclx` and PNG `cICP` (ITU-T H.273).

use crate::Section;

pub fn primaries(v: u32) -> String {
    match v {
        1 => "BT.709",
        4 => "BT.470 System M",
        5 => "BT.601 PAL / BT.470 System B,G",
        6 => "BT.601 NTSC / SMPTE 170M",
        7 => "SMPTE 240M",
        8 => "Generic film",
        9 => "BT.2020",
        10 => "SMPTE ST 428 (XYZ)",
        11 => "DCI-P3",
        12 => "Display P3",
        22 => "EBU Tech 3213",
        2 | 0 => "Unspecified",
        n => return format!("Code {n}"),
    }
    .to_string()
}

pub fn transfer(v: u32) -> String {
    match v {
        1 => "BT.709",
        4 => "Gamma 2.2",
        5 => "Gamma 2.8",
        6 => "SMPTE 170M",
        7 => "SMPTE 240M",
        8 => "Linear",
        11 => "IEC 61966-2-4",
        13 => "sRGB",
        14 => "BT.2020 (10-bit)",
        15 => "BT.2020 (12-bit)",
        16 => "PQ (SMPTE ST 2084)",
        17 => "SMPTE ST 428",
        18 => "HLG (ARIB STD-B67)",
        2 | 0 => "Unspecified",
        n => return format!("Code {n}"),
    }
    .to_string()
}

pub fn matrix(v: u32) -> String {
    match v {
        0 => "Identity (RGB)",
        1 => "BT.709",
        4 => "FCC 73.682",
        5 => "BT.601 PAL",
        6 => "BT.601 NTSC / SMPTE 170M",
        7 => "SMPTE 240M",
        8 => "YCgCo",
        9 => "BT.2020 non-constant",
        10 => "BT.2020 constant",
        14 => "ICtCp",
        2 => "Unspecified",
        n => return format!("Code {n}"),
    }
    .to_string()
}

/// The dynamic-range label a viewer cares about, from the transfer function.
pub fn dynamic_range(transfer: u32) -> &'static str {
    match transfer {
        16 => "HDR10 / PQ",
        18 => "HLG",
        _ => "SDR",
    }
}

pub fn add_colour(sec: &mut Section, prim: u32, trc: u32, mat: u32, full_range: Option<bool>) {
    sec.add("Color primaries", primaries(prim));
    sec.add("Transfer characteristics", transfer(trc));
    sec.add("Matrix coefficients", matrix(mat));
    if let Some(full) = full_range {
        sec.add("Color range", if full { "Full" } else { "Limited" });
    }
    sec.add("Dynamic range", dynamic_range(trc));
}
