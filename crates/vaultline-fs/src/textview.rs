//! What the text viewer shows for a file: plain text with smarter decoding,
//! JSON formatted, CSV/TSV as an aligned table, and every document format
//! converted to text by [`crate::docs`].
//!
//! `read_text` is the single entry point the FFI calls; it replaces the old
//! plain reader at the same path, so the FFI and the Kotlin viewer are unchanged.

use std::io::{self, ErrorKind};
use std::path::Path;

use encoding_rs::Encoding;

use crate::docs::{self, Sink};
use crate::{ext_of, TextPreview, TEXT_MAX_BYTES};

/// Everything the viewer will try to open as text, beyond [`crate::TEXT_EXT`].
const MORE_TEXT_EXT: &[&str] = &[
    "mdown", "mkd", "mdx", "adoc", "asciidoc", "org", "diz", "ndjson", "json5", "jsonc", "geojson",
    "xsd", "xsl", "xslt", "plist", "config", "editorconfig", "tab", "lrc", "scss", "sass", "less",
    "cjs", "vue", "svelte", "scala", "groovy", "pyw", "cc", "cxx", "hh", "hxx", "fs", "vb", "fish",
    "psm1", "pm", "mm", "jl", "dart", "ex", "exs", "erl", "hrl", "hs", "clj", "cljs", "lisp", "el",
    "scm", "ml", "nim", "zig", "v", "vhd", "vhdl", "sv", "asm", "s", "bib", "cls", "sty", "tf",
    "tfvars", "hcl", "proto", "graphql", "gql", "cmake", "mk", "make", "dockerfile", "gitattributes",
    "lock", "sum", "mod", "ics", "vcf", "eml", "opml", "rss", "atom", "wsdl", "csproj", "sln",
    "pro", "pri", "qml", "ui", "iml", "manifest", "pbxproj", "strings", "po", "gcode", "nc", "kml",
    "gpx", "tcx", "pgn", "sgf", "ahk", "au3", "reg", "inf", "url", "desktop", "service", "rules",
    "sol", "m3u", "m3u8", "pls", "cue", "ipynb", "bat", "tpl", "j2", "njk", "hbs", "ejs", "pug",
    "styl", "coffee", "elm", "purs", "rkt", "tcl", "awk", "sed", "gd", "glsl", "hlsl", "frag",
    "vert", "wgsl", "cu", "cl", "f90", "f95", "for", "cob", "pas", "dpr", "d", "ada", "adb", "ads",
];

const TEXT_NAMES: &[&str] = &[
    "readme", "license", "licence", "copying", "notice", "makefile", "dockerfile", "changelog",
    "authors", "contributors", "todo", "gemfile", "rakefile", "procfile", "vagrantfile",
    "jenkinsfile", "cmakelists", ".gitignore", ".gitattributes", ".editorconfig", ".env",
    ".bashrc", ".zshrc", ".profile", ".npmrc", ".dockerignore", ".prettierrc", ".eslintrc",
];

/// True for anything [`read_text`] can show: text by extension or name, and every
/// document format with a converter.
pub fn is_viewable_name(name: &str) -> bool {
    match ext_of(name) {
        Some(ext) => {
            let e = ext.as_str();
            crate::TEXT_EXT.contains(&e) || MORE_TEXT_EXT.contains(&e) || docs::is_document_ext(e)
        }
        None => TEXT_NAMES.contains(&name.to_ascii_lowercase().as_str()),
    }
}

/// True when the first bytes of the file look like text. Used for files whose
/// name says nothing (no extension, `.dat`, `.1`): one 8 KB read, no decoding.
pub fn looks_text_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else { return false };
    let mut head = Vec::with_capacity(8192);
    if file.take(8192).read_to_end(&mut head).is_err() || head.is_empty() {
        return false;
    }
    if sniff_utf16(&head).is_some() {
        return true;
    }
    if head.starts_with(&[0xEF, 0xBB, 0xBF]) || head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    !crate::looks_binary(&head)
}

pub fn read_text(path: &Path, max_bytes: usize) -> io::Result<TextPreview> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let ext = ext_of(name);

    if let Some(e) = ext.as_deref() {
        if docs::is_document_ext(e) {
            return read_document(path, e, max_bytes);
        }
    }

    let mut preview = crate::read_plain_text(path, max_bytes)?;
    match ext.as_deref() {
        Some("csv") | Some("tsv") | Some("tab") => {
            let delimiter = if ext.as_deref() == Some("csv") { sniff_delimiter(&preview.text) } else { '\t' };
            preview.text = csv_table(&preview.text, delimiter, preview.truncated);
            preview.encoding = "CSV · table view";
            preview.lines = preview.text.lines().count();
        }
        Some("json") | Some("geojson") | Some("json5") | Some("jsonc") => {
            if let Some(pretty) = pretty_json(&preview.text) {
                preview.text = pretty;
                preview.encoding = "JSON · formatted";
                preview.lines = preview.text.lines().count();
            }
        }
        _ => {}
    }
    Ok(preview)
}

fn read_document(path: &Path, ext: &str, max_bytes: usize) -> io::Result<TextPreview> {
    let cap = max_bytes.clamp(1024, TEXT_MAX_BYTES);
    let total = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    match docs::read_document(path, ext, cap) {
        Ok(doc) => {
            let lines = doc.text.lines().count();
            Ok(TextPreview {
                text: doc.text,
                bytes: total,
                truncated: doc.truncated,
                encoding: doc.label,
                lines,
            })
        }
        Err(docs::DocError::Io(e)) => Err(e),
        Err(other) => Err(io::Error::new(ErrorKind::InvalidData, other.message())),
    }
}

// --- decoding ------------------------------------------------------------------

/// UTF-16 without a BOM (Windows `Unicode` text files, many exports): the zero
/// bytes of Latin text fall on every other position.
pub fn sniff_utf16(bytes: &[u8]) -> Option<(String, &'static str)> {
    let probe = &bytes[..bytes.len().min(512)];
    if probe.len() < 4 {
        return None;
    }
    let (mut even_zero, mut odd_zero) = (0usize, 0usize);
    for (i, &b) in probe.iter().enumerate() {
        if b == 0 {
            if i % 2 == 0 { even_zero += 1 } else { odd_zero += 1 }
        }
    }
    let pairs = probe.len() / 2;
    let little = odd_zero * 10 > pairs * 3 && even_zero * 20 < pairs;
    let big = even_zero * 10 > pairs * 3 && odd_zero * 20 < pairs;
    if little {
        let units = crate::utf16_units(bytes, true);
        Some((String::from_utf16_lossy(&units), "UTF-16 LE"))
    } else if big {
        let units = crate::utf16_units(bytes, false);
        Some((String::from_utf16_lossy(&units), "UTF-16 BE"))
    } else {
        None
    }
}

/// Text that is not valid UTF-8: honour a declared charset, otherwise assume
/// Windows-1252 (the usual culprit) rather than show replacement characters.
/// UTF-8 that was cut mid-character by the preview limit is still UTF-8.
pub fn decode_legacy(bytes: &[u8]) -> (String, &'static str) {
    match std::str::from_utf8(bytes) {
        Ok(s) => return (s.to_string(), "UTF-8"),
        Err(e) if e.error_len().is_none() => {
            let s = String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned();
            return (s, "UTF-8");
        }
        Err(_) => {}
    }
    if let Some(enc) = declared_charset(bytes) {
        let (text, _, _) = enc.decode(bytes);
        return (text.into_owned(), enc.name());
    }
    let (text, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
    (text.into_owned(), "Windows-1252 (guess)")
}

/// For HTML: UTF-8 when it is, else the declared or guessed legacy charset.
pub fn decode_markup(bytes: &[u8]) -> (String, &'static str) {
    if let Some(body) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return (String::from_utf8_lossy(body).into_owned(), "UTF-8 BOM");
    }
    decode_legacy(bytes)
}

fn declared_charset(bytes: &[u8]) -> Option<&'static Encoding> {
    let head: Vec<u8> = bytes.iter().take(1024).map(|b| b.to_ascii_lowercase()).collect();
    let text = String::from_utf8_lossy(&head);
    for key in ["charset=", "encoding=", "coding:", "coding="] {
        if let Some(at) = text.find(key) {
            let rest = &text[at + key.len()..];
            let label: String = rest
                .trim_start_matches(['"', '\'', ' '])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'))
                .collect();
            if let Some(enc) = Encoding::for_label(label.as_bytes()) {
                return Some(enc);
            }
        }
    }
    None
}

// --- JSON ----------------------------------------------------------------------

/// Re-indents JSON that arrived minified (three lines or fewer). Works on the
/// token stream without parsing values, so a preview cut in the middle of a
/// document still formats what is there.
fn pretty_json(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if !(trimmed.starts_with('{') || trimmed.starts_with('[')) || trimmed.lines().count() > 3 {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = trimmed.chars().peekable();
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("  ");
        }
    };
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '{' | '[' => {
                out.push(c);
                let closes = matches!((c, chars.peek()), ('{', Some('}')) | ('[', Some(']')));
                if closes {
                    out.push(chars.next().unwrap_or(' '));
                } else {
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Some(out)
}

// --- CSV -----------------------------------------------------------------------

fn sniff_delimiter(text: &str) -> char {
    let first: String = text.lines().take(3).collect::<Vec<_>>().join("\n");
    let count = |d: char| first.chars().filter(|&c| c == d).count();
    let (comma, semi, tab) = (count(','), count(';'), count('\t'));
    if tab > comma && tab > semi {
        '\t'
    } else if semi > comma {
        ';'
    } else {
        ','
    }
}

/// RFC 4180-style records (quotes, doubled quotes, newlines inside quotes).
fn parse_csv(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => in_quotes = true,
            c if c == delimiter => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                if rows.len() >= docs_max_rows() {
                    return rows;
                }
            }
            c => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

fn docs_max_rows() -> usize {
    3000
}

fn csv_table(text: &str, delimiter: char, truncated: bool) -> String {
    let mut rows = parse_csv(text, delimiter);
    if truncated {
        rows.pop(); // the last record was cut by the preview limit
    }
    if rows.is_empty() {
        return text.to_string();
    }
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0).min(60);
    let mut sink = Sink::new(TEXT_MAX_BYTES);
    docs::render_grid(&rows, cols, &mut sink);
    sink.text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewable_names() {
        assert!(is_viewable_name("notes.md"));
        assert!(is_viewable_name("config.yaml"));
        assert!(is_viewable_name("Report.DOCX"));
        assert!(is_viewable_name("Dockerfile"));
        assert!(is_viewable_name(".gitignore"));
        assert!(!is_viewable_name("movie.mkv"));
        assert!(!is_viewable_name("photo.jpg"));
    }

    #[test]
    fn legacy_encodings_do_not_show_replacement_marks() {
        let (text, label) = decode_legacy(b"Caf\xe9 au lait");
        assert_eq!(text, "Caf\u{e9} au lait");
        assert_eq!(label, "Windows-1252 (guess)");
        let (text, label) = decode_legacy(b"<meta charset=\"koi8-r\">\xf0\xd2\xc9\xd7\xc5\xd4");
        assert!(text.contains("\u{41f}"));
        assert_eq!(label, "KOI8-R");
    }

    #[test]
    fn a_cut_utf8_character_is_still_utf8() {
        let bytes = "ab\u{20ac}".as_bytes();
        let (text, label) = decode_legacy(&bytes[..bytes.len() - 1]);
        assert_eq!(text, "ab");
        assert_eq!(label, "UTF-8");
    }

    #[test]
    fn utf16_without_bom() {
        let mut bytes = Vec::new();
        for u in "Hello world".encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        let (text, label) = sniff_utf16(&bytes).unwrap();
        assert_eq!(text, "Hello world");
        assert_eq!(label, "UTF-16 LE");
    }

    #[test]
    fn json_is_formatted() {
        let pretty = pretty_json(r#"{"a":[1,2],"b":{"c":"x,y"},"d":[]}"#).unwrap();
        assert_eq!(pretty, "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {\n    \"c\": \"x,y\"\n  },\n  \"d\": []\n}");
        assert!(pretty_json("{\n\"a\":1,\n\"b\":2,\n\"c\":3\n}").is_none());
    }

    #[test]
    fn csv_handles_quotes_and_semicolons() {
        assert_eq!(sniff_delimiter("a;b;c\n1;2;3"), ';');
        let rows = parse_csv("a,\"b,c\",\"d\"\"e\"\n1,2,3\n", ',');
        assert_eq!(rows[0], vec!["a", "b,c", "d\"e"]);
        assert_eq!(rows[1], vec!["1", "2", "3"]);
    }
}
