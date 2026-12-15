//! Smoke tests on files built in the test itself (no fixtures needed). Real-file
//! checks (MP4, MKV, HEIC, FLAC …) belong in `media-samples/` and are listed in README.md.

use std::path::PathBuf;

fn temp(name: &str, bytes: &[u8]) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("vaultline-info-{}-{name}", std::process::id()));
    std::fs::write(&p, bytes).unwrap();
    p
}

fn value<'a>(rep: &'a vaultline_info::Report, section: &str, key: &str) -> Option<&'a str> {
    rep.sections
        .iter()
        .find(|s| s.title == section)?
        .fields
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

#[test]
fn png_reports_sixteen_bit_depth() {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    // IHDR: 4x2, 16-bit, colour type 2 (RGB), deflate, no filter, no interlace
    png.extend_from_slice(&[0, 0, 0, 13]);
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 2, 16, 2, 0, 0, 0]);
    png.extend_from_slice(&[0, 0, 0, 0]); // CRC (not checked)
    png.extend_from_slice(&[0, 0, 0, 0]);
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&[0, 0, 0, 0]);
    let path = temp("depth16.png", &png);
    let rep = vaultline_info::inspect(&path);
    assert_eq!(rep.kind, "png");
    assert_eq!(value(&rep, "Image", "Bit depth"), Some("16 bits per channel"));
    assert_eq!(value(&rep, "Image", "Color space"), Some("RGB"));
    assert_eq!(value(&rep, "Image", "Width"), Some("4 pixels"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_png_named_jpg_is_flagged() {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&[0, 0, 0, 13]);
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0, 0, 0, 0]);
    let path = temp("liar.jpg", &png);
    let rep = vaultline_info::inspect(&path);
    assert!(value(&rep, "General", "Extension check").unwrap_or("").contains("content is png"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn text_files_get_line_endings_and_encoding() {
    let path = temp("notes.txt", b"one\r\ntwo\r\nthree\r\n");
    let rep = vaultline_info::inspect(&path);
    assert_eq!(rep.kind, "text");
    assert_eq!(value(&rep, "Text", "Line endings"), Some("Windows (CRLF)"));
    assert_eq!(value(&rep, "Text", "Encoding"), Some("ASCII"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn garbage_and_empty_files_do_not_panic() {
    let empty = temp("empty.bin", b"");
    let _ = vaultline_info::inspect(&empty);
    let junk = temp("junk.bin", &[0x00, 0xFF, 0x13, 0x37, 0x00, 0x00, 0x01]);
    let rep = vaultline_info::inspect(&junk);
    assert_eq!(rep.kind, "unknown");
    let _ = std::fs::remove_file(empty);
    let _ = std::fs::remove_file(junk);
}
