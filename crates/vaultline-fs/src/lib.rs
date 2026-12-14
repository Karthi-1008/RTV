#![forbid(unsafe_code)]
//! Directory semantics on top of any [`vaultline_vfs::VirtualFs`].
//!
//! Everything here is backend-agnostic and allocation-frugal: it runs on a
//! 1 GB-RAM ARMv7 TV, so a 10k-entry folder must not build a tree of strings we
//! then throw away. Sorting is done on the entry vector in place.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use vaultline_vfs::{Entry, EntryKind, ListMode, Result, VirtualFs};

pub mod docs;
pub mod ops;
mod textview;

pub use textview::{is_viewable_name, looks_text_file, read_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaClass {
    Folder,
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Apk,
    Font,
    Other,
}

impl MediaClass {
    pub fn id(self) -> &'static str {
        match self {
            MediaClass::Folder => "folder",
            MediaClass::Image => "image",
            MediaClass::Video => "video",
            MediaClass::Audio => "audio",
            MediaClass::Document => "document",
            MediaClass::Archive => "archive",
            MediaClass::Apk => "apk",
            MediaClass::Font => "font",
            MediaClass::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaClass::Folder => "Folder",
            MediaClass::Image => "Image",
            MediaClass::Video => "Video",
            MediaClass::Audio => "Audio",
            MediaClass::Document => "Document",
            MediaClass::Archive => "Archive",
            MediaClass::Apk => "App package",
            MediaClass::Font => "Font",
            MediaClass::Other => "File",
        }
    }

    pub fn is_media(self) -> bool {
        matches!(self, MediaClass::Image | MediaClass::Video | MediaClass::Audio)
    }
}

const IMAGE_EXT: &[&str] = &[
    "jpg", "jpeg", "jpe", "png", "gif", "webp", "bmp", "ico", "tif", "tiff", "pnm", "ppm", "pgm",
    "pbm", "tga", "hdr", "exr", "qoi", "svg", "avif", "heic", "heif", "jxl", "jp2", "j2k", "dng",
    "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "3fr",
    "erf", "kdc", "mrw", "x3f", "iiq",
    // Added with the format pack: JPEG/PNG aliases, farbfeld, JPEG 2000 and SVG
    // variants, and more camera RAW containers that carry a JPEG preview.
    "jfif", "jfi", "pjpeg", "pjp", "apng", "dib", "wbmp", "ff", "jpf", "jpx", "j2c", "jpc", "svgz",
    "rwl", "dcr", "k25", "mef", "mos", "gpr", "fff",
];

const VIDEO_EXT: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "ts", "m2ts", "mts", "flv", "3gp", "3g2", "wmv",
    "asf", "vob", "mxf", "ogv", "mpg", "mpeg", "m2v", "divx", "rmvb",
];

const AUDIO_EXT: &[&str] = &[
    "mp3", "m4a", "aac", "flac", "alac", "wav", "opus", "ogg", "oga", "wma", "ape", "dsf", "dff",
    "mka", "aiff", "aif",
];

const DOC_EXT: &[&str] = &[
    "pdf", "txt", "md", "epub", "rtf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "csv",
    "json", "xml", "log", "srt", "ass", "ssa", "vtt",
];

const ARCHIVE_EXT: &[&str] = &[
    "zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "iso", "cab", "lz", "lzma",
];

const FONT_EXT: &[&str] = &["ttf", "otf", "woff", "woff2", "ttc"];

pub fn ext_of(name: &str) -> Option<String> {
    let dot = name.rfind('.')?;
    if dot == 0 || dot + 1 >= name.len() {
        return None;
    }
    let ext = &name[dot + 1..];
    if ext.len() > 8 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

pub fn classify(entry: &Entry) -> MediaClass {
    if entry.kind == EntryKind::Dir {
        return MediaClass::Folder;
    }
    let Some(ext) = ext_of(&entry.name) else {
        return if textview::is_viewable_name(&entry.name) {
            MediaClass::Document
        } else {
            MediaClass::Other
        };
    };
    let e = ext.as_str();
    if IMAGE_EXT.contains(&e) {
        MediaClass::Image
    } else if VIDEO_EXT.contains(&e) {
        MediaClass::Video
    } else if AUDIO_EXT.contains(&e) {
        MediaClass::Audio
    } else if DOC_EXT.contains(&e) || textview::is_viewable_name(&entry.name) {
        MediaClass::Document
    } else if ARCHIVE_EXT.contains(&e) {
        MediaClass::Archive
    } else if FONT_EXT.contains(&e) {
        MediaClass::Font
    } else if e == "apk" || e == "apks" || e == "xapk" {
        MediaClass::Apk
    } else {
        MediaClass::Other
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Modified,
    Kind,
}

impl SortKey {
    pub fn parse(s: &str) -> SortKey {
        match s {
            "size" => SortKey::Size,
            "modified" | "date" => SortKey::Modified,
            "kind" | "type" => SortKey::Kind,
            _ => SortKey::Name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

impl SortDir {
    pub fn parse(s: &str) -> SortDir {
        if s.eq_ignore_ascii_case("desc") {
            SortDir::Desc
        } else {
            SortDir::Asc
        }
    }
}

/// Case-insensitive natural ordering: `clip2` sorts before `clip10`, and
/// `A`/`a` tie-break deterministically so listings never reshuffle between runs.
///
/// Allocation-free on purpose: a 10k-entry sort performs ~133k comparisons, and
/// lowercasing both sides per comparison cost more than the directory read
/// itself on this ARMv7 TV.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        natural_cmp_ascii(a.as_bytes(), b.as_bytes())
    } else {
        natural_cmp_unicode(a, b)
    }
}

fn natural_cmp_ascii(a: &[u8], b: &[u8]) -> Ordering {
    let mut i = 0usize;
    let mut j = 0usize;
    while i < a.len() && j < b.len() {
        let ca = a[i];
        let cb = b[j];
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let a_end = digit_end(a, i);
            let b_end = digit_end(b, j);
            match cmp_digit_slices(&a[i..a_end], &b[j..b_end]) {
                Ordering::Equal => {
                    i = a_end;
                    j = b_end;
                }
                other => return other,
            }
        } else {
            let la = ca.to_ascii_lowercase();
            let lb = cb.to_ascii_lowercase();
            if la != lb {
                return la.cmp(&lb);
            }
            i += 1;
            j += 1;
        }
    }
    match (i < a.len(), j < b.len()) {
        (false, false) => a.cmp(b),
        (false, true) => Ordering::Less,
        _ => Ordering::Greater,
    }
}

fn digit_end(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    end
}

fn cmp_digit_slices(a: &[u8], b: &[u8]) -> Ordering {
    let a = strip_leading_zeros(a);
    let b = strip_leading_zeros(b);
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn strip_leading_zeros(mut s: &[u8]) -> &[u8] {
    while let [b'0', rest @ ..] = s {
        s = rest;
    }
    s
}

fn natural_cmp_unicode(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(ca), Some(cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let na = take_digits(&mut ai);
                    let nb = take_digits(&mut bi);
                    match cmp_digit_runs(&na, &nb) {
                        Ordering::Equal => continue,
                        other => return other,
                    }
                }
                let la = lower_char(ca);
                let lb = lower_char(cb);
                if la == lb {
                    ai.next();
                    bi.next();
                } else {
                    return la.cmp(&lb);
                }
            }
        }
    }
}

fn lower_char(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        // Non-ASCII folding is single-char here; full case folding is not worth
        // an allocation per comparison, and ties fall back to byte order.
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn take_digits<I: Iterator<Item = char>>(it: &mut std::iter::Peekable<I>) -> String {
    let mut out = String::new();
    while let Some(c) = it.peek().copied() {
        if c.is_ascii_digit() {
            out.push(c);
            it.next();
        } else {
            break;
        }
    }
    out
}

fn cmp_digit_runs(a: &str, b: &str) -> Ordering {
    let at = a.trim_start_matches('0');
    let bt = b.trim_start_matches('0');
    match at.len().cmp(&bt.len()) {
        Ordering::Equal => at.cmp(bt),
        other => other,
    }
}

pub fn sort(entries: &mut [Entry], key: SortKey, dir: SortDir) {
    // Unstable on purpose: duplicate names cannot exist in one directory, and
    // natural_cmp is a total order with a deterministic tie-break.
    entries.sort_unstable_by(|a, b| {
        // Folders first is a hard rule: it is what makes a dense list usable.
        let a_dir = a.kind == EntryKind::Dir;
        let b_dir = b.kind == EntryKind::Dir;
        if a_dir != b_dir {
            return if a_dir { Ordering::Less } else { Ordering::Greater };
        }

        let ord = match key {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            SortKey::Size => a.size.cmp(&b.size).then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Modified => a
                .modified_ms
                .unwrap_or(0)
                .cmp(&b.modified_ms.unwrap_or(0))
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Kind => classify(a)
                .id()
                .cmp(classify(b).id())
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };

        if dir == SortDir::Desc {
            ord.reverse()
        } else {
            ord
        }
    });
}

pub fn list_sorted(
    fs: &dyn VirtualFs,
    dir: &Path,
    key: SortKey,
    dir_order: SortDir,
) -> Result<Vec<Entry>> {
    list_sorted_mode(fs, dir, key, dir_order, ListMode::NamesAndMetadata)
}

pub fn list_sorted_mode(
    fs: &dyn VirtualFs,
    dir: &Path,
    key: SortKey,
    dir_order: SortDir,
    mode: ListMode,
) -> Result<Vec<Entry>> {
    let mut entries = match mode {
        ListMode::NamesOnly => fs.list_names(dir)?,
        ListMode::NamesAndMetadata => fs.list(dir)?,
    };
    sort(&mut entries, key, dir_order);
    Ok(entries)
}

/// Breadth-first name search from `root`, newest filter first. Stops at `limit`
/// so a query on a 58 GB drive cannot allocate an unbounded result set.
pub fn search(fs: &dyn VirtualFs, root: &Path, query: &str, limit: usize) -> Vec<Entry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() || limit == 0 {
        return Vec::new();
    }

    const MAX_DEPTH: usize = 24;
    let mut out = Vec::with_capacity(limit.min(128));
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            continue;
        }
        let Ok(entries) = fs.list(&dir) else { continue };
        for entry in entries {
            if entry.kind == EntryKind::Dir && !entry.name.starts_with('.') {
                stack.push((entry.path.clone(), depth + 1));
            }
            if entry.name.to_lowercase().contains(&q) {
                out.push(entry);
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}

/// Extensions the text viewer will open. Deliberately narrow: this is a
/// preview, not an editor, and a wrong guess on a binary file is worse than
/// showing the details sheet.
pub const TEXT_EXT: &[&str] = &[
    "txt", "text", "md", "markdown", "rst", "log", "nfo", "json", "jsonl", "xml", "yaml", "yml",
    "toml", "ini", "cfg", "conf", "properties", "env", "csv", "tsv", "srt", "vtt", "ass", "ssa",
    "html", "htm", "css", "js", "mjs", "ts", "jsx", "tsx", "kt", "kts", "java", "py", "rs", "c",
    "h", "cpp", "hpp", "cs", "go", "sh", "bash", "zsh", "bat", "cmd", "ps1", "sql", "gradle",
    "gitignore", "diff", "patch", "tex", "lua", "rb", "php", "swift", "pl", "r", "m", "vim",
];

/// True when the viewer can show this name: text by extension or well-known
/// name, plus every document format with a converter (see `textview`).
pub fn is_text_name(name: &str) -> bool {
    textview::is_viewable_name(name)
}

/// Hard ceiling for one text preview. The shell paginates, so this is only an
/// upper bound on what can ever cross the FFI boundary.
pub const TEXT_MAX_BYTES: usize = 512 * 1024;

#[derive(Debug)]
pub struct TextPreview {
    pub text: String,
    pub bytes: u64,
    pub truncated: bool,
    pub encoding: &'static str,
    pub lines: usize,
}

/// Reads at most `max_bytes` of a text file, detecting UTF-8/UTF-16 BOMs.
///
/// Binary files are rejected with `InvalidData` rather than rendered as noise:
/// on a TV, mojibake looks like a bug in the app, not in the file.
pub(crate) fn read_plain_text(path: &Path, max_bytes: usize) -> std::io::Result<TextPreview> {
    use std::io::Read;

    let mut file = std::fs::File::open(path)?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let cap = max_bytes.clamp(1, TEXT_MAX_BYTES);

    let mut bytes = Vec::with_capacity(cap.min(64 * 1024));
    let mut chunk = [0u8; 16 * 1024];
    while bytes.len() < cap {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        let take = (cap - bytes.len()).min(read);
        bytes.extend_from_slice(&chunk[..take]);
        if take < read {
            break;
        }
    }

    let truncated = total > bytes.len() as u64;
    let (mut text, encoding) = decode_text(&bytes)?;

    // Never end mid-line when the cut was ours: a half line reads like data loss.
    if truncated {
        if let Some(cut) = text.rfind('\n') {
            if text.len() - cut < 4096 {
                text.truncate(cut + 1);
            }
        }
    }

    let lines = text.lines().count();
    Ok(TextPreview {
        text,
        bytes: total,
        truncated,
        encoding,
        lines,
    })
}

fn decode_text(bytes: &[u8]) -> std::io::Result<(String, &'static str)> {
    use std::io::ErrorKind;

    if let Some(body) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Ok((String::from_utf8_lossy(body).into_owned(), "UTF-8 BOM"));
    }
    if let Some(body) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units = utf16_units(body, true);
        return Ok((String::from_utf16_lossy(&units), "UTF-16 LE"));
    }
    if let Some(body) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units = utf16_units(body, false);
        return Ok((String::from_utf16_lossy(&units), "UTF-16 BE"));
    }

    if let Some(decoded) = textview::sniff_utf16(bytes) {
        return Ok(decoded);
    }
    if looks_binary(bytes) {
        return Err(std::io::Error::new(
            ErrorKind::InvalidData,
            "This looks like a binary file, not text.",
        ));
    }

    Ok(textview::decode_legacy(bytes))
}

fn utf16_units(body: &[u8], little_endian: bool) -> Vec<u16> {
    let pairs = body.len() & !1;
    let mut units = Vec::with_capacity(pairs / 2);
    let mut index = 0;
    while index + 1 < pairs {
        units.push(if little_endian {
            u16::from_le_bytes([body[index], body[index + 1]])
        } else {
            u16::from_be_bytes([body[index], body[index + 1]])
        });
        index += 2;
    }
    units
}

pub(crate) fn looks_binary(bytes: &[u8]) -> bool {
    let probe = &bytes[..bytes.len().min(8192)];
    if probe.is_empty() {
        return false;
    }
    let mut control = 0usize;
    for &b in probe {
        if b == 0 {
            return true;
        }
        let printable = matches!(b, 0x09 | 0x0A | 0x0C | 0x0D) || (0x20..=0x7E).contains(&b);
        if !printable && b < 0x80 {
            control += 1;
        }
    }
    // UTF-8 continuation bytes are >= 0x80, so they never count as control.
    control * 100 > probe.len() * 10
}

pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = n as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else if value < 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn entry(name: &str, kind: EntryKind, size: u64) -> Entry {
        Entry {
            name: name.to_string(),
            path: PathBuf::from(name),
            kind,
            size,
            modified_ms: None,
        }
    }

    #[test]
    fn natural_order_is_human_order() {
        let mut names = ["clip10.mkv", "clip2.mkv", "Clip1.mkv", "clip.mkv"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            ["clip.mkv", "Clip1.mkv", "clip2.mkv", "clip10.mkv"]
        );
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        assert_eq!(
            natural_cmp("a18446744073709551616", "a2"),
            Ordering::Greater
        );
    }

    #[test]
    fn folders_always_lead_even_when_sorting_desc() {
        let mut items = vec![
            entry("b.mkv", EntryKind::File, 9),
            entry("a", EntryKind::Dir, 0),
            entry("c.mkv", EntryKind::File, 1),
        ];
        sort(&mut items, SortKey::Size, SortDir::Desc);
        assert_eq!(items[0].name, "a");
        assert_eq!(items[1].name, "b.mkv");
        assert_eq!(items[2].name, "c.mkv");
    }

    #[test]
    fn classifies_the_formats_we_promise() {
        assert_eq!(classify(&entry("IMG_0042.HEIC", EntryKind::File, 1)), MediaClass::Image);
        assert_eq!(classify(&entry("A7III.ARW", EntryKind::File, 1)), MediaClass::Image);
        assert_eq!(classify(&entry("movie.10bit.mkv", EntryKind::File, 1)), MediaClass::Video);
        assert_eq!(classify(&entry("noext", EntryKind::File, 1)), MediaClass::Other);
        assert_eq!(classify(&entry("dir.jpg", EntryKind::Dir, 0)), MediaClass::Folder);
        assert_eq!(classify(&entry(".hidden", EntryKind::File, 1)), MediaClass::Other);
    }

    #[test]
    fn sizes_read_like_a_file_manager() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(1536), "1.5 KB");
        assert_eq!(human_bytes(1_775_054_431), "1.7 GB");
    }

    #[test]
    fn text_extensions_are_narrow() {
        assert!(is_text_name("README"));
        assert!(is_text_name("notes.md"));
        assert!(is_text_name("config.yaml"));
        assert!(!is_text_name("photo.jpg"));
        assert!(!is_text_name("movie.mkv"));
    }

    #[test]
    fn weird_extensions_are_not_mistaken_for_types() {
        assert_eq!(ext_of("archive.tar.gz").as_deref(), Some("gz"));
        assert_eq!(ext_of(".bashrc"), None);
        assert_eq!(ext_of("trailing."), None);
        assert_eq!(ext_of("photo.JPEG").as_deref(), Some("jpeg"));
        assert_eq!(ext_of("a.thisisnotanext"), None);
    }
}
