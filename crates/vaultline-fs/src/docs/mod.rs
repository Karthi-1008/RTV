//! Document previews: PDF is rendered by the platform (`PdfViewer`); everything
//! else here is turned into plain text (or an aligned table) and shown in the
//! existing text viewer, so a document costs no new screen and no new focus
//! rules. This is a *reading* view, not a layout engine: fonts, images, page
//! breaks, comments and macros are left out on purpose.
//!
//! Every converter is bounded: it reads at most a few tens of MB of XML, stops
//! as soon as the output cap is reached, and never allocates in proportion to
//! the file's claimed size. Encrypted files are reported as such, never guessed.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

mod cfb;
mod epub;
mod legacy;
mod odf;
mod ooxml;
mod rtf;
pub mod xmlscan;

use zip::ZipArchive;

/// Cap on one decompressed XML part. A spreadsheet sheet can be hundreds of MB
/// of XML; the preview only ever needs the top of it.
pub(crate) const PART_CAP: u64 = 24 * 1024 * 1024;
/// Rows kept per sheet and columns kept per row in a table view.
pub(crate) const MAX_ROWS: usize = 3000;
pub(crate) const MAX_COLS: usize = 60;
/// Legacy (OLE2) files are read whole; refuse beyond this.
pub(crate) const MAX_LEGACY_FILE: u64 = 64 * 1024 * 1024;

#[derive(Debug)]
pub enum DocError {
    Protected,
    Corrupt(String),
    Io(io::Error),
}

impl DocError {
    pub fn message(&self) -> String {
        match self {
            DocError::Protected => {
                "This document is password-protected, so it cannot be previewed.".to_string()
            }
            DocError::Corrupt(why) => format!("This document could not be read: {why}"),
            DocError::Io(e) => e.to_string(),
        }
    }
}

impl From<io::Error> for DocError {
    fn from(e: io::Error) -> Self {
        DocError::Io(e)
    }
}

pub(crate) fn corrupt(why: &str) -> DocError {
    DocError::Corrupt(why.to_string())
}

pub struct DocText {
    pub text: String,
    /// Shown as the "encoding" fact; contains `table` when the text is an
    /// aligned table, which turns off line wrapping in the viewer.
    pub label: &'static str,
    pub truncated: bool,
}

/// Output buffer with a hard cap; converters stop as soon as `full` is set.
pub struct Sink {
    pub text: String,
    cap: usize,
    pub full: bool,
}

impl Sink {
    pub fn new(cap: usize) -> Self {
        Sink {
            text: String::new(),
            cap,
            full: false,
        }
    }

    pub fn push(&mut self, s: &str) {
        if self.full {
            return;
        }
        let room = self.cap.saturating_sub(self.text.len());
        if s.len() <= room {
            self.text.push_str(s);
            return;
        }
        let mut cut = room;
        while cut > 0 && !s.is_char_boundary(cut) {
            cut -= 1;
        }
        self.text.push_str(&s[..cut]);
        self.full = true;
    }

    pub fn line(&mut self, s: &str) {
        self.push(s);
        self.push("\n");
    }

    pub fn ends_blank(&self) -> bool {
        self.text.is_empty() || self.text.ends_with("\n\n")
    }
}

const DOCUMENT_EXT: &[&str] = &[
    "docx", "docm", "dotx", "dotm", "xlsx", "xlsm", "xltx", "xltm", "pptx", "pptm", "ppsx",
    "potx", "odt", "ott", "ods", "ots", "odp", "otp", "epub", "rtf", "doc", "dot", "xls", "xlt",
    "ppt", "pps", "pot", "html", "htm", "xhtml",
];

pub fn is_document_ext(ext: &str) -> bool {
    DOCUMENT_EXT.contains(&ext)
}

pub fn read_document(path: &Path, ext: &str, cap: usize) -> Result<DocText, DocError> {
    let mut sink = Sink::new(cap);
    let label: &'static str = match ext {
        "docx" | "docm" | "dotx" | "dotm" => {
            ooxml::docx(&mut open_zip(path)?, &mut sink)?;
            "DOCX · text view"
        }
        "xlsx" | "xlsm" | "xltx" | "xltm" => {
            ooxml::xlsx(&mut open_zip(path)?, &mut sink)?;
            "XLSX · table view"
        }
        "pptx" | "pptm" | "ppsx" | "potx" => {
            ooxml::pptx(&mut open_zip(path)?, &mut sink)?;
            "PPTX · text view"
        }
        "odt" | "ott" => {
            odf::odf(&mut open_zip(path)?, odf::Kind::Text, &mut sink)?;
            "ODT · text view"
        }
        "ods" | "ots" => {
            odf::odf(&mut open_zip(path)?, odf::Kind::Sheet, &mut sink)?;
            "ODS · table view"
        }
        "odp" | "otp" => {
            odf::odf(&mut open_zip(path)?, odf::Kind::Slides, &mut sink)?;
            "ODP · text view"
        }
        "epub" => {
            epub::epub(&mut open_zip(path)?, &mut sink)?;
            "EPUB · text view"
        }
        "rtf" => {
            let bytes = read_capped(path, 16 * 1024 * 1024)?;
            rtf::rtf_to_text(&bytes, &mut sink);
            "RTF · text view"
        }
        "doc" | "dot" => {
            legacy::doc(path, &mut sink)?;
            "DOC · text view"
        }
        "xls" | "xlt" => {
            legacy::xls(path, &mut sink)?;
            "XLS · table view"
        }
        "ppt" | "pps" | "pot" => {
            legacy::ppt(path, &mut sink)?;
            "PPT · text view"
        }
        "html" | "htm" | "xhtml" => {
            let bytes = read_capped(path, 8 * 1024 * 1024)?;
            let (decoded, _) = crate::textview::decode_markup(&bytes);
            sink.push(&xmlscan::html_to_text(decoded.as_bytes()));
            "HTML · text view"
        }
        other => return Err(corrupt(&format!("no converter for .{other}"))),
    };
    let truncated = sink.full;
    let mut text = sink.text;
    if text.trim().is_empty() {
        text = "(This document has no text to show. It may contain only images or drawings.)\n"
            .to_string();
    }
    Ok(DocText {
        text,
        label,
        truncated,
    })
}

fn read_capped(path: &Path, cap: u64) -> io::Result<Vec<u8>> {
    let mut buf = Vec::new();
    File::open(path)?.take(cap).read_to_end(&mut buf)?;
    Ok(buf)
}

pub(crate) type Zip = ZipArchive<File>;

/// OOXML/ODF/EPUB are ZIP files; an *encrypted* OOXML file is an OLE2 container
/// instead, which is how a password-protected .docx is told apart from a broken one.
pub(crate) fn open_zip(path: &Path) -> Result<Zip, DocError> {
    let mut file = File::open(path)?;
    let mut magic = [0u8; 8];
    let read = file.read(&mut magic)?;
    if read >= 8 && magic == [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1] {
        return Err(DocError::Protected);
    }
    ZipArchive::new(File::open(path)?).map_err(|e| corrupt(&format!("not a valid ZIP package ({e})")))
}

pub(crate) fn read_part(zip: &mut Zip, name: &str) -> Option<Vec<u8>> {
    let file = zip.by_name(name).ok()?;
    let mut buf = Vec::new();
    file.take(PART_CAP).read_to_end(&mut buf).ok()?;
    Some(buf)
}

pub(crate) fn part_names(zip: &Zip) -> Vec<String> {
    zip.file_names().map(|s| s.to_string()).collect()
}

// --- tables ---------------------------------------------------------------

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub more_rows: bool,
}

/// Aligned text tables, one block per sheet. Column widths come from the first
/// rows only so one long cell cannot push every column off the screen.
pub fn render_sheets(sheets: &[Sheet], sink: &mut Sink) {
    for (index, sheet) in sheets.iter().enumerate() {
        if sink.full {
            return;
        }
        if index > 0 {
            sink.push("\n");
        }
        let cols = sheet.rows.iter().map(|r| r.len()).max().unwrap_or(0).min(MAX_COLS);
        sink.line(&format!(
            "\u{2501}\u{2501} {}  ({} rows \u{d7} {} cols) \u{2501}\u{2501}",
            sheet.name,
            sheet.rows.len(),
            cols
        ));
        render_grid(&sheet.rows, cols, sink);
        if sheet.more_rows {
            sink.line("\u{2026} more rows not shown");
        }
    }
}

pub fn render_grid(rows: &[Vec<String>], cols: usize, sink: &mut Sink) {
    let mut widths = vec![1usize; cols];
    for row in rows.iter().take(300) {
        for (c, cell) in row.iter().take(cols).enumerate() {
            widths[c] = widths[c].max(cell.chars().count().min(26));
        }
    }
    for row in rows {
        if sink.full {
            return;
        }
        let mut line = String::new();
        for c in 0..cols {
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            let flat: String = cell
                .chars()
                .map(|ch| if ch == '\n' || ch == '\r' || ch == '\t' { ' ' } else { ch })
                .collect();
            let width = widths[c];
            let count = flat.chars().count();
            let shown: String = if count > width {
                flat.chars().take(width.saturating_sub(1)).chain(std::iter::once('\u{2026}')).collect()
            } else {
                flat
            };
            line.push_str(&shown);
            if c + 1 < cols {
                for _ in shown.chars().count()..width + 2 {
                    line.push(' ');
                }
            }
        }
        sink.line(line.trim_end());
    }
}

// --- numbers and dates ----------------------------------------------------

/// `12`, `3.5`, `0.1` — never `0.1000000000000001` or `1e0`.
pub(crate) fn format_number(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    let mut s = format!("{:.10}", v);
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

/// Days since 1970-01-01 -> (year, month, day). Howard Hinnant's civil algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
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

/// An Excel serial date (1900 system) as `YYYY-MM-DD` or `YYYY-MM-DD HH:MM`.
pub(crate) fn excel_date(serial: f64) -> String {
    if !serial.is_finite() || serial < 0.0 || serial > 2_958_465.0 {
        return format_number(serial);
    }
    let day = serial.floor();
    // Excel's 1900 system counts a non-existent 1900-02-29, hence the 25569/25568 split.
    let days_since_epoch = if day >= 61.0 { day - 25_569.0 } else { day - 25_568.0 };
    let (y, m, d) = civil_from_days(days_since_epoch as i64);
    let frac = serial - day;
    if frac < 1e-9 {
        return format!("{y:04}-{m:02}-{d:02}");
    }
    let minutes = (frac * 1440.0).round() as u32;
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

/// `B` -> 1, `AA` -> 26 (zero-based column index of an A1 reference).
pub(crate) fn column_index(reference: &str) -> usize {
    let mut n = 0usize;
    for ch in reference.chars().take_while(|c| c.is_ascii_alphabetic()) {
        n = n * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    n.saturating_sub(1)
}

pub(crate) fn row_index(reference: &str) -> usize {
    reference
        .trim_start_matches(|c: char| c.is_ascii_alphabetic())
        .parse::<usize>()
        .unwrap_or(1)
        .saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_match_excel() {
        assert_eq!(excel_date(1.0), "1900-01-01");
        assert_eq!(excel_date(43831.0), "2020-01-01");
        assert_eq!(excel_date(45000.5), "2023-03-15 12:00");
    }

    #[test]
    fn column_letters() {
        assert_eq!(column_index("A1"), 0);
        assert_eq!(column_index("AA10"), 26);
        assert_eq!(row_index("B12"), 11);
    }

    #[test]
    fn numbers_are_tidy() {
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(0.1 + 0.2), "0.3");
    }

    #[test]
    fn grid_aligns_and_truncates() {
        let mut sink = Sink::new(10_000);
        let rows = vec![
            vec!["a".to_string(), "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string()],
            vec!["cc".to_string(), "d".to_string()],
        ];
        render_grid(&rows, 2, &mut sink);
        assert!(sink.text.lines().next().unwrap().contains('\u{2026}'));
        assert!(sink.text.lines().nth(1).unwrap().starts_with("cc "));
    }
}
