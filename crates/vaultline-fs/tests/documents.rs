//! End-to-end checks of the document previews against real files written by
//! python-docx, openpyxl, python-pptx, odfpy, EbookLib and xlwt.

use std::path::PathBuf;

use vaultline_fs::read_text;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn show(name: &str) -> (String, &'static str) {
    let preview = read_text(&fixture(name), 512 * 1024).unwrap_or_else(|e| panic!("{name}: {e}"));
    println!("--- {name} [{}]\n{}", preview.encoding, preview.text);
    (preview.text, preview.encoding)
}

#[test]
fn docx_keeps_headings_lists_and_tables() {
    let (text, label) = show("sample.docx");
    assert_eq!(label, "DOCX · text view");
    assert!(text.contains("# Quarterly Report"));
    assert!(text.contains("# Summary"));
    assert!(text.contains("Revenue grew by 12% & costs fell."));
    assert!(text.contains("\u{2022} First point"));
    assert!(text.contains("Region | Q1 | Q2"));
    assert!(text.contains("North | 10 | 12"));
}

#[test]
fn xlsx_is_a_table_with_dates_and_tidy_numbers() {
    let (text, label) = show("sample.xlsx");
    assert_eq!(label, "XLSX · table view");
    assert!(text.contains("Sales"));
    assert!(text.contains("Widget"));
    assert!(text.contains("2024-03-15"));
    assert!(text.contains("2024-03-16 13:30"));
    assert!(text.contains("0.3"));
    assert!(!text.contains("0.30000000000000004"));
    assert!(text.contains("w\u{f6}rld"));
}

#[test]
fn pptx_lists_slides_and_notes() {
    let (text, _) = show("sample.pptx");
    assert!(text.contains("Slide 1"));
    assert!(text.contains("Launch Plan"));
    assert!(text.contains("Ship on Friday"));
    assert!(text.contains("Remember the demo"));
    assert!(text.contains("Slide 2"));
    assert!(text.contains("Thanks"));
}

#[test]
fn opendocument_text_and_sheets() {
    let (text, _) = show("sample.odt");
    assert!(text.contains("# ODF Title"));
    assert!(text.contains("Body text here."));
    let (text, label) = show("sample.ods");
    assert_eq!(label, "ODS · table view");
    assert!(text.contains("Data"));
    assert!(text.contains("2.5"));
}

#[test]
fn epub_reads_the_spine_in_order() {
    let (text, _) = show("sample.epub");
    let one = text.find("Chapter One").expect("chapter one");
    let two = text.find("Chapter Two").expect("chapter two");
    assert!(one < two);
    assert!(text.contains("It was a dark night."));
    assert!(text.contains("Tiny Book"));
}

#[test]
fn legacy_xls_reads_strings_numbers_and_dates() {
    let (text, label) = show("sample.xls");
    assert_eq!(label, "XLS · table view");
    assert!(text.contains("Legacy"));
    assert!(text.contains("Alpha"));
    assert!(text.contains("42"));
    assert!(text.contains("2021-06-01"));
    // Far enough down to prove the shared-string table survived its CONTINUE records.
    assert!(text.contains("row-01499"));
    assert!(text.contains("-\u{e9}-"));
}

#[test]
fn rtf_html_and_plain_variants() {
    let (text, _) = show("sample.rtf");
    assert!(text.contains("Title"));
    assert!(text.contains("caf\u{e9}"));
    assert!(text.contains("\u{20ac}"));
    let (text, _) = show("sample.html");
    assert!(text.contains("## Hi"));
    assert!(text.contains("One two"));
    assert!(text.contains("a | b"));
    let (text, _) = show("data.csv");
    assert!(text.contains("hello, world"));
    let (text, label) = show("min.json");
    assert_eq!(label, "JSON · formatted");
    assert!(text.contains("\"b\": null"));
    let (text, label) = show("latin1.txt");
    assert_eq!(text, "Caf\u{e9} cr\u{e8}me");
    assert_eq!(label, "Windows-1252 (guess)");
    let (text, _) = show("sample.md");
    assert!(text.starts_with("# Title"));
}

#[test]
fn an_encrypted_or_broken_package_is_reported_not_shown() {
    let dir = std::env::temp_dir().join(format!("vaultline-docs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let broken = dir.join("broken.docx");
    std::fs::write(&broken, b"this is not a zip file at all").unwrap();
    let err = read_text(&broken, 4096).unwrap_err();
    assert!(err.to_string().contains("could not be read"), "{err}");

    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.extend_from_slice(&[0u8; 600]);
    let locked = dir.join("locked.xlsx");
    std::fs::write(&locked, &ole).unwrap();
    let err = read_text(&locked, 4096).unwrap_err();
    assert!(err.to_string().contains("password-protected"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
