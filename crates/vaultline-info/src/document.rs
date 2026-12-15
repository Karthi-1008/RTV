//! Documents, packages and plain files: PDF, Office/OpenDocument/EPUB packages,
//! legacy Office, RTF, fonts, other archives, and text files.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::bytes::*;
use crate::{Report, Section};

pub fn looks_like_text(head: &[u8]) -> bool {
    if head.is_empty() {
        return false;
    }
    if head.starts_with(&[0xEF, 0xBB, 0xBF]) || head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let sample = &head[..head.len().min(8192)];
    if sample.contains(&0) {
        // UTF-16 without a BOM has a zero in every other byte.
        let zeros_odd = sample.iter().skip(1).step_by(2).filter(|&&b| b == 0).count();
        return zeros_odd * 3 > sample.len() / 2 && sample.iter().step_by(2).filter(|&&b| b == 0).count() * 20 < sample.len();
    }
    let control = sample.iter().filter(|&&b| b < 0x09 || (0x0E..0x20).contains(&b) && b != 0x1B).count();
    control * 50 < sample.len()
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Text of the first `<tag ...>…</tag>` (tag given with its prefix, e.g. `dc:title`).
fn tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut from = 0;
    while let Some(rel) = xml[from..].find(&open) {
        let start = from + rel + open.len();
        let next = xml[start..].chars().next()?;
        if next == '>' || next == ' ' || next == '/' {
            let gt = xml[start..].find('>')? + start;
            if xml[..gt].ends_with('/') {
                return None;
            }
            let close = format!("</{tag}>");
            let end = xml[gt + 1..].find(&close)? + gt + 1;
            let text = unescape(xml[gt + 1..end].trim());
            return if text.is_empty() { None } else { Some(text) };
        }
        from = start;
    }
    None
}

fn attr_value(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let at = xml.find(&format!("<{tag}"))?;
    let end = xml[at..].find('>')? + at;
    let seg = &xml[at..end];
    let key = format!("{attr}=\"");
    let s = seg.find(&key)? + key.len();
    Some(seg[s..s + seg[s..].find('"')?].to_string())
}

fn iso_date(s: &str) -> String {
    s.replace('T', " ").trim_end_matches('Z').to_string() + if s.ends_with('Z') { " UTC" } else { "" }
}

// --- PDF --------------------------------------------------------------------------

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn pdf_string(hay: &[u8], key: &str) -> Option<String> {
    let k = format!("/{key}");
    let mut from = 0;
    while let Some(rel) = find(&hay[from..], k.as_bytes()) {
        let mut p = from + rel + k.len();
        // reject longer names such as /TitleX
        if hay.get(p).map(|c| c.is_ascii_alphanumeric()).unwrap_or(false) {
            from = p;
            continue;
        }
        while hay.get(p).map(|c| c.is_ascii_whitespace()).unwrap_or(false) {
            p += 1;
        }
        let mut raw: Vec<u8> = Vec::new();
        match hay.get(p)? {
            b'(' => {
                let mut depth = 1;
                p += 1;
                while let Some(&c) = hay.get(p) {
                    p += 1;
                    match c {
                        b'\\' => {
                            if let Some(&n) = hay.get(p) {
                                p += 1;
                                raw.push(match n { b'n' => b'\n', b'r' => b'\r', b't' => b'\t', other => other });
                            }
                        }
                        b'(' => { depth += 1; raw.push(c); }
                        b')' => { depth -= 1; if depth == 0 { break; } raw.push(c); }
                        _ => raw.push(c),
                    }
                    if raw.len() > 2000 { break; }
                }
            }
            b'<' if hay.get(p + 1) != Some(&b'<') => {
                p += 1;
                let mut digits = Vec::new();
                while let Some(&c) = hay.get(p) {
                    p += 1;
                    if c == b'>' { break; }
                    if c.is_ascii_hexdigit() { digits.push(c); }
                    if digits.len() > 4000 { break; }
                }
                for pair in digits.chunks(2) {
                    let s = String::from_utf8_lossy(pair).to_string();
                    raw.push(u8::from_str_radix(&format!("{s:0<2}"), 16).unwrap_or(0));
                }
            }
            _ => { from = p; continue; }
        }
        let text = if raw.starts_with(&[0xFE, 0xFF]) { utf16(&raw[2..], true) } else if raw.starts_with(&[0xFF, 0xFE]) { utf16(&raw[2..], false) } else { raw.iter().map(|&c| c as char).collect() };
        let text = text.trim().to_string();
        if !text.is_empty() { return Some(text); }
        from = p;
    }
    None
}

fn pdf_date(s: &str) -> String {
    let d = s.trim_start_matches("D:");
    let digits: String = d.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 8 {
        let mut out = format!("{}-{}-{}", &digits[0..4], &digits[4..6], &digits[6..8]);
        if digits.len() >= 12 { out += &format!(" {}:{}", &digits[8..10], &digits[10..12]); }
        if digits.len() >= 14 { out += &format!(":{}", &digits[12..14]); }
        return out;
    }
    s.to_string()
}

pub fn pdf(file: &mut File, size: u64, rep: &mut Report) {
    let head = read_at(file, 0, 1024 * 1024).unwrap_or_default();
    let tail = if size > 2 * 1024 * 1024 { read_at(file, size - 2 * 1024 * 1024, 2 * 1024 * 1024).unwrap_or_default() } else { Vec::new() };
    let both: Vec<&[u8]> = vec![&head, &tail];
    let has = |needle: &str| both.iter().any(|h| find(h, needle.as_bytes()).is_some());

    let mut doc = Section::new("Document");
    let version = String::from_utf8_lossy(head.get(5..8).unwrap_or(b"")).to_string();
    doc.add("Format", "PDF");
    doc.add("PDF version", version.clone());
    if has("/Linearized") { doc.add("Fast web view", "Yes (linearized)"); }

    // Largest /Count is the page tree root.
    let mut pages = 0u64;
    for h in &both {
        let mut from = 0;
        while let Some(rel) = find(&h[from..], b"/Count") {
            let mut p = from + rel + 6;
            while h.get(p).map(|c| c.is_ascii_whitespace()).unwrap_or(false) { p += 1; }
            let n: String = h[p.min(h.len())..].iter().take_while(|c| c.is_ascii_digit()).take(7).map(|&c| c as char).collect();
            if let Ok(v) = n.parse::<u64>() { pages = pages.max(v); }
            from = p.max(from + 1);
        }
    }
    if pages > 0 { doc.add("Pages", pages.to_string()); }

    for h in &both {
        if let Some(rel) = find(h, b"/MediaBox") {
            let seg = &h[rel + 9..(rel + 120).min(h.len())];
            let text = String::from_utf8_lossy(seg).to_string();
            let nums: Vec<f64> = text.split(|c: char| c == '[' || c == ']' || c.is_whitespace()).filter_map(|t| t.parse().ok()).take(4).collect();
            if nums.len() == 4 {
                let (w, hh) = ((nums[2] - nums[0]).abs(), (nums[3] - nums[1]).abs());
                let near = |a: f64, b: f64| (a - b).abs() < 4.0;
                let name = [("A4", 595.0, 842.0), ("US Letter", 612.0, 792.0), ("US Legal", 612.0, 1008.0), ("A3", 842.0, 1191.0), ("A5", 420.0, 595.0)]
                    .iter().find(|(_, pw, ph)| (near(w, *pw) && near(hh, *ph)) || (near(w, *ph) && near(hh, *pw))).map(|(n, _, _)| format!(" ({n})")).unwrap_or_default();
                doc.add("Page size", format!("{w:.0} × {hh:.0} pt ({:.0} × {:.0} mm){name}", w / 72.0 * 25.4, hh / 72.0 * 25.4));
                break;
            }
        }
    }
    doc.add("Encrypted", if has("/Encrypt") { "Yes (password or permissions)" } else { "No" });
    doc.add("Tagged PDF", if has("/MarkInfo") { "Yes" } else { "No" });
    if has("/AcroForm") { doc.add("Form fields", "Yes"); }
    if has("/ByteRange") { doc.add("Digital signature", "Present"); }
    if has("/EmbeddedFile") { doc.add("Attachments", "Embedded files present"); }
    if has("/JavaScript") || has("/JS ") { doc.add("JavaScript", "Present"); }
    if has("pdfaid:part") { doc.add("PDF/A", "Declared"); }
    if has("<x:xmpmeta") { doc.add("XMP metadata", "Present"); }
    if version.starts_with("1.") && !has("/Info") && !has("/Producer") {
        doc.add("Note", "Document info may be inside compressed object streams and was not read");
    }

    let mut meta = Section::new("Metadata");
    for (key, label) in [("Title", "Title"), ("Author", "Author"), ("Subject", "Subject"), ("Keywords", "Keywords"), ("Creator", "Creating application"), ("Producer", "PDF producer")] {
        let v = both.iter().find_map(|h| pdf_string(h, key));
        if let Some(v) = v { meta.add(label, v); }
    }
    for (key, label) in [("CreationDate", "Created"), ("ModDate", "Modified")] {
        if let Some(v) = both.iter().find_map(|h| pdf_string(h, key)) { meta.add(label, pdf_date(&v)); }
    }

    rep.general().set("Format", "PDF");
    rep.push(doc);
    rep.push(meta);
}

// --- ZIP family ---------------------------------------------------------------------

fn read_entry(z: &mut zip::ZipArchive<File>, name: &str, cap: u64) -> Option<String> {
    let mut e = z.by_name(name).ok()?;
    let mut buf = Vec::new();
    (&mut e).take(cap).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

pub fn zip_family(path: &Path, ext: &str, rep: &mut Report) {
    let Ok(file) = File::open(path) else { return };
    let Ok(mut z) = zip::ZipArchive::new(file) else {
        rep.general().set("Format", "ZIP (damaged or unsupported)");
        return;
    };
    let names: Vec<String> = z.file_names().map(|s| s.to_string()).collect();
    let has = |n: &str| names.iter().any(|x| x == n);
    let mimetype = read_entry(&mut z, "mimetype", 200).unwrap_or_default();

    let (format, kind) = if has("word/document.xml") { ("Microsoft Word (OOXML)", "docx") }
        else if has("xl/workbook.xml") { ("Microsoft Excel (OOXML)", "xlsx") }
        else if has("ppt/presentation.xml") { ("Microsoft PowerPoint (OOXML)", "pptx") }
        else if mimetype.starts_with("application/vnd.oasis.opendocument.text") { ("OpenDocument Text", "odf") }
        else if mimetype.starts_with("application/vnd.oasis.opendocument.spreadsheet") { ("OpenDocument Spreadsheet", "odf") }
        else if mimetype.starts_with("application/vnd.oasis.opendocument.presentation") { ("OpenDocument Presentation", "odf") }
        else if mimetype.starts_with("application/epub") { ("EPUB e-book", "epub") }
        else if has("AndroidManifest.xml") { ("Android package (APK)", "apk") }
        else if has("META-INF/MANIFEST.MF") { ("Java archive (JAR)", "jar") }
        else { ("ZIP archive", "zip") };

    let mut arch = Section::new("Archive");
    let (mut comp, mut raw, mut encrypted, mut dirs) = (0u64, 0u64, 0usize, 0usize);
    let mut largest: (u64, String) = (0, String::new());
    let mut methods: Vec<String> = Vec::new();
    for i in 0..z.len().min(100_000) {
        let Ok(e) = z.by_index_raw(i) else { continue };
        comp += e.compressed_size();
        raw += e.size();
        if e.encrypted() { encrypted += 1; }
        if e.is_dir() { dirs += 1; }
        if e.size() > largest.0 { largest = (e.size(), e.name().to_string()); }
        let m = format!("{:?}", e.compression());
        if !methods.contains(&m) { methods.push(m); }
    }
    arch.add("Entries", format!("{} files, {} folders", names.len() - dirs, dirs));
    arch.add("Compressed size", human_size(comp));
    arch.add("Uncompressed size", human_size(raw));
    if raw > 0 { arch.add("Compression ratio", format!("{:.2}", raw as f64 / comp.max(1) as f64)); }
    arch.add("Compression methods", methods.join(", "));
    if encrypted > 0 { arch.add("Encrypted entries", encrypted.to_string()); }
    if largest.0 > 0 { arch.add("Largest entry", format!("{} ({})", largest.1, human_size(largest.0))); }
    let comment = z.comment();
    if !comment.is_empty() { arch.add("Archive comment", String::from_utf8_lossy(comment).trim().to_string()); }

    let mut doc = Section::new("Document");
    let mut meta = Section::new("Metadata");
    match kind {
        "docx" | "xlsx" | "pptx" => {
            doc.add("Format", format);
            let core = read_entry(&mut z, "docProps/core.xml", 64 * 1024).unwrap_or_default();
            let app = read_entry(&mut z, "docProps/app.xml", 64 * 1024).unwrap_or_default();
            meta.add("Title", tag_text(&core, "dc:title").unwrap_or_default());
            meta.add("Subject", tag_text(&core, "dc:subject").unwrap_or_default());
            meta.add("Author", tag_text(&core, "dc:creator").unwrap_or_default());
            meta.add("Last modified by", tag_text(&core, "cp:lastModifiedBy").unwrap_or_default());
            meta.add("Created", tag_text(&core, "dcterms:created").map(|s| iso_date(&s)).unwrap_or_default());
            meta.add("Modified", tag_text(&core, "dcterms:modified").map(|s| iso_date(&s)).unwrap_or_default());
            meta.add("Revision", tag_text(&core, "cp:revision").unwrap_or_default());
            meta.add("Keywords", tag_text(&core, "cp:keywords").unwrap_or_default());
            meta.add("Application", tag_text(&app, "Application").unwrap_or_default());
            meta.add("Application version", tag_text(&app, "AppVersion").unwrap_or_default());
            meta.add("Company", tag_text(&app, "Company").unwrap_or_default());
            doc.add("Pages", tag_text(&app, "Pages").unwrap_or_default());
            doc.add("Words", tag_text(&app, "Words").unwrap_or_default());
            doc.add("Characters", tag_text(&app, "Characters").unwrap_or_default());
            doc.add("Slides", tag_text(&app, "Slides").unwrap_or_default());
            doc.add("Hidden slides", tag_text(&app, "HiddenSlides").unwrap_or_default());
            doc.add("Total editing time", tag_text(&app, "TotalTime").map(|m| format!("{m} min")).unwrap_or_default());
            let sheets = names.iter().filter(|n| n.starts_with("xl/worksheets/sheet")).count();
            if sheets > 0 { doc.add("Worksheets", sheets.to_string()); }
            let media = names.iter().filter(|n| n.contains("/media/")).count();
            if media > 0 { doc.add("Embedded images/media", media.to_string()); }
            if has("word/vbaProject.bin") || has("xl/vbaProject.bin") || has("ppt/vbaProject.bin") { doc.add("Macros", "Present (VBA project)"); }
            if names.iter().any(|n| n.contains("comments")) { doc.add("Comments", "Present"); }
        }
        "odf" => {
            doc.add("Format", format);
            let m = read_entry(&mut z, "meta.xml", 64 * 1024).unwrap_or_default();
            meta.add("Title", tag_text(&m, "dc:title").unwrap_or_default());
            meta.add("Author", tag_text(&m, "meta:initial-creator").unwrap_or_default());
            meta.add("Last modified by", tag_text(&m, "dc:creator").unwrap_or_default());
            meta.add("Created", tag_text(&m, "meta:creation-date").map(|s| iso_date(&s)).unwrap_or_default());
            meta.add("Modified", tag_text(&m, "dc:date").map(|s| iso_date(&s)).unwrap_or_default());
            meta.add("Application", tag_text(&m, "meta:generator").unwrap_or_default());
            doc.add("Pages", attr_value(&m, "meta:document-statistic", "meta:page-count").unwrap_or_default());
            doc.add("Words", attr_value(&m, "meta:document-statistic", "meta:word-count").unwrap_or_default());
            doc.add("Tables", attr_value(&m, "meta:document-statistic", "meta:table-count").unwrap_or_default());
        }
        "epub" => {
            doc.add("Format", format);
            let container = read_entry(&mut z, "META-INF/container.xml", 8192).unwrap_or_default();
            if let Some(opf_path) = attr_value(&container, "rootfile", "full-path") {
                let opf = read_entry(&mut z, &opf_path, 256 * 1024).unwrap_or_default();
                doc.add("EPUB version", attr_value(&opf, "package", "version").unwrap_or_default());
                meta.add("Title", tag_text(&opf, "dc:title").unwrap_or_default());
                meta.add("Author", tag_text(&opf, "dc:creator").unwrap_or_default());
                meta.add("Language", tag_text(&opf, "dc:language").unwrap_or_default());
                meta.add("Publisher", tag_text(&opf, "dc:publisher").unwrap_or_default());
                meta.add("Published", tag_text(&opf, "dc:date").unwrap_or_default());
                meta.add("Identifier", tag_text(&opf, "dc:identifier").unwrap_or_default());
                doc.add("Chapters (spine items)", opf.matches("<itemref").count().to_string());
            }
        }
        "apk" => doc.add("Note", "AndroidManifest.xml is binary XML and is not decoded here"),
        _ => {}
    }

    let g = rep.general();
    g.set("Format", format);
    let _ = ext;
    rep.push(doc);
    rep.push(meta);
    rep.push(arch);
}

// --- legacy Office, RTF, fonts, other archives ------------------------------------------

pub fn ole(ext: &str, rep: &mut Report) {
    let name = match ext {
        "doc" | "dot" => "Microsoft Word 97-2003 (OLE2)",
        "xls" | "xlt" => "Microsoft Excel 97-2003 (OLE2)",
        "ppt" | "pps" | "pot" => "Microsoft PowerPoint 97-2003 (OLE2)",
        "msg" => "Outlook message (OLE2)",
        "msi" => "Windows Installer package (OLE2)",
        _ => "OLE2 compound file",
    };
    rep.general().set("Format", name);
    let mut doc = Section::new("Document");
    doc.add("Container", "Compound File Binary (OLE2)");
    doc.add("Note", "Open the file to read its text; the viewer converts it");
    rep.push(doc);
}

pub fn rtf(head: &[u8], rep: &mut Report) {
    let text = String::from_utf8_lossy(&head[..head.len().min(64 * 1024)]).to_string();
    let mut doc = Section::new("Document");
    doc.add("Format", "Rich Text Format");
    doc.add("Character set", ["\\ansi", "\\mac", "\\pc", "\\pca"].iter().find(|c| text.contains(**c)).map(|c| c.trim_start_matches('\\').to_string()).unwrap_or_default());
    if let Some(at) = text.find("\\ansicpg") {
        let n: String = text[at + 8..].chars().take_while(|c| c.is_ascii_digit()).collect();
        doc.add("Code page", n);
    }
    let group = |name: &str| -> Option<String> {
        let at = text.find(&format!("{{\\{name} "))? + name.len() + 3;
        let end = text[at..].find('}')? + at;
        Some(text[at..end].trim().to_string())
    };
    let mut meta = Section::new("Metadata");
    meta.add("Title", group("title").unwrap_or_default());
    meta.add("Author", group("author").unwrap_or_default());
    meta.add("Operator", group("operator").unwrap_or_default());
    rep.general().set("Format", "RTF");
    rep.push(doc);
    rep.push(meta);
}

pub fn font(file: &mut File, size: u64, head: &[u8], rep: &mut Report) {
    let mut sec = Section::new("Font");
    let signature = fourcc(head.get(0..4).unwrap_or(b""));
    if signature == "wOFF" || signature == "wOF2" {
        sec.add("Format", if signature == "wOFF" { "WOFF (web font)" } else { "WOFF2 (web font)" });
        sec.add("Flavor", match fourcc(head.get(4..8).unwrap_or(b"")).as_str() { "OTTO" => "OpenType (CFF)", _ => "TrueType" });
        sec.add("Tables", be16(head, 12).unwrap_or(0).to_string());
        sec.add("Uncompressed font size", human_size(be32(head, 16).unwrap_or(0) as u64));
        sec.add("Note", "Names are inside compressed tables and are not read");
        rep.general().set("Format", "Web font");
        rep.push(sec);
        return;
    }
    let tables = be16(head, 4).unwrap_or(0) as usize;
    let mut dir: Vec<(String, u64, u64)> = Vec::new();
    for i in 0..tables.min(64) {
        let o = 12 + i * 16;
        let (Some(off), Some(len)) = (be32(head, o + 8), be32(head, o + 12)) else { break };
        dir.push((fourcc(&head[o..o + 4]), off as u64, len as u64));
    }
    let has = |t: &str| dir.iter().any(|(n, _, _)| n == t);
    let find = |t: &str| dir.iter().find(|(n, _, _)| n == t).cloned();
    sec.add("Format", if signature == "OTTO" { "OpenType (CFF outlines)" } else { "TrueType / OpenType (glyf outlines)" });
    if has("fvar") { sec.add("Variable font", "Yes"); }
    if has("COLR") || has("CBDT") || has("sbix") || has("SVG ") { sec.add("Color glyphs", "Yes"); }
    if let Some((_, off, _)) = find("maxp") {
        if let Some(b) = read_at(file, off, 6) { sec.add("Glyphs", be16(&b, 4).unwrap_or(0).to_string()); }
    }
    if let Some((_, off, _)) = find("head") {
        if let Some(b) = read_at(file, off, 20) { sec.add("Units per em", be16(&b, 18).unwrap_or(0).to_string()); }
    }
    if let Some((_, off, _)) = find("OS/2") {
        if let Some(b) = read_at(file, off, 8) { sec.add("Weight class", be16(&b, 4).unwrap_or(0).to_string()); }
    }
    let mut names = Section::new("Names");
    if let Some((_, off, len)) = find("name") {
        if let Some(b) = read_at(file, off, len.min(64 * 1024) as usize) {
            let count = be16(&b, 2).unwrap_or(0) as usize;
            let str_off = be16(&b, 4).unwrap_or(0) as usize;
            for i in 0..count.min(200) {
                let r = 6 + i * 12;
                let (Some(plat), Some(id), Some(l), Some(o)) = (be16(&b, r), be16(&b, r + 6), be16(&b, r + 8), be16(&b, r + 10)) else { break };
                let label = match id { 0 => "Copyright", 1 => "Family", 2 => "Style", 4 => "Full name", 5 => "Version", 8 => "Manufacturer", 9 => "Designer", 13 => "License", _ => continue };
                if names.has(label) { continue; }
                let Some(raw) = b.get(str_off + o as usize..str_off + o as usize + l as usize) else { continue };
                let text = if plat == 3 || plat == 0 { utf16(raw, true) } else { raw.iter().map(|&c| c as char).collect() };
                names.add(label, text);
            }
        }
    }
    let _ = size;
    rep.general().set("Format", "Font");
    rep.push(sec);
    rep.push(names);
}

pub fn archive_other(kind: &str, head: &[u8], rep: &mut Report) {
    let mut sec = Section::new("Archive");
    match kind {
        "gzip" => {
            sec.add("Format", "gzip");
            sec.add("Compression method", if head.get(2) == Some(&8) { "Deflate" } else { "Other" });
            if let Some(m) = le32(head, 4) { if m > 0 { sec.add("Modified", unix_date(m as i64)); } }
            sec.add("Operating system", match head.get(9).copied().unwrap_or(255) { 0 => "FAT", 3 => "Unix", 7 => "Macintosh", 11 => "NTFS", _ => "Unknown" });
            if head.get(3).map(|f| f & 8 != 0).unwrap_or(false) && head.get(3).map(|f| f & 4 == 0).unwrap_or(false) {
                sec.add("Original name", cstr(head.get(10..).unwrap_or(b"")));
            }
        }
        "rar" => {
            sec.add("Format", "RAR");
            sec.add("Version", if head.get(6) == Some(&1) { "RAR 5.x" } else { "RAR 4.x or older" });
        }
        "7z" => {
            sec.add("Format", "7-Zip");
            sec.add("Format version", format!("{}.{}", head.get(6).copied().unwrap_or(0), head.get(7).copied().unwrap_or(0)));
        }
        _ => {
            sec.add("Format", "tar");
            sec.add("First entry", cstr(head.get(0..100).unwrap_or(b"")));
            let oct = |r: std::ops::Range<usize>| head.get(r).map(|b| u64::from_str_radix(cstr(b).trim(), 8).unwrap_or(0)).unwrap_or(0);
            sec.add("First entry size", human_size(oct(124..136)));
            let m = oct(136..148);
            if m > 0 { sec.add("First entry modified", unix_date(m as i64)); }
        }
    }
    rep.general().set("Format", sec.fields.first().map(|f| f.1.clone()).unwrap_or_default());
    rep.push(sec);
}

// --- text files -------------------------------------------------------------------------

pub fn text(file: &mut File, size: u64, head: &[u8], ext: &str, rep: &mut Report) {
    let data = read_at(file, 0, 8 * 1024 * 1024).unwrap_or_default();
    let truncated = (data.len() as u64) < size;
    let mut sec = Section::new("Text");

    let (encoding, body_start, wide): (&str, usize, Option<bool>) = if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        ("UTF-8 with BOM", 3, None)
    } else if data.starts_with(&[0xFF, 0xFE]) {
        ("UTF-16 LE with BOM", 2, Some(false))
    } else if data.starts_with(&[0xFE, 0xFF]) {
        ("UTF-16 BE with BOM", 2, Some(true))
    } else {
        let zeros_odd = data.iter().take(512).skip(1).step_by(2).filter(|&&b| b == 0).count();
        let zeros_even = data.iter().take(512).step_by(2).filter(|&&b| b == 0).count();
        if zeros_odd > 8 && zeros_even == 0 { ("UTF-16 LE (no BOM)", 0, Some(false)) }
        else if zeros_even > 8 && zeros_odd == 0 { ("UTF-16 BE (no BOM)", 0, Some(true)) }
        else if std::str::from_utf8(&data).is_ok() || (truncated && std::str::from_utf8(&data[..data.len().saturating_sub(3)]).is_ok()) {
            if data.is_ascii() { ("ASCII", 0, None) } else { ("UTF-8", 0, None) }
        } else {
            ("8-bit legacy (probably Windows-1252 or another code page)", 0, None)
        }
    };

    let content: String = match wide {
        Some(be) => utf16(&data[body_start..], be),
        None => String::from_utf8_lossy(&data[body_start..]).into_owned(),
    };

    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    let bytes = content.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        match c {
            b'\n' => if i > 0 && bytes[i - 1] == b'\r' { crlf += 1 } else { lf += 1 },
            b'\r' => if bytes.get(i + 1) != Some(&b'\n') { cr += 1 },
            _ => {}
        }
    }
    let lines = content.lines().count();
    let longest = content.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    let words = content.split_whitespace().count();
    let tab_lines = content.lines().filter(|l| l.starts_with('\t')).count();
    let space_lines = content.lines().filter(|l| l.starts_with("  ")).count();

    sec.add("Format", "Plain text");
    sec.add("Encoding", encoding);
    sec.add("Line endings", match (crlf > 0, lf > 0, cr > 0) {
        (true, false, false) => "Windows (CRLF)".to_string(),
        (false, true, false) => "Unix (LF)".to_string(),
        (false, false, true) => "Classic Mac (CR)".to_string(),
        (false, false, false) => "No line breaks".to_string(),
        _ => format!("Mixed (CRLF {crlf}, LF {lf}, CR {cr})"),
    });
    let suffix = if truncated { "+ (first 8 MiB counted)" } else { "" };
    sec.add("Lines", format!("{lines}{suffix}"));
    sec.add("Words", format!("{words}{suffix}"));
    sec.add("Characters", format!("{}{suffix}", content.chars().count()));
    sec.add("Longest line", format!("{longest} characters"));
    if tab_lines + space_lines > 0 {
        sec.add("Indentation", if tab_lines > space_lines { "Tabs" } else { "Spaces" });
    }
    sec.add("Ends with newline", if content.ends_with('\n') { "Yes" } else { "No" });
    if content.starts_with("#!") {
        sec.add("Script interpreter", content.lines().next().unwrap_or("").trim_start_matches("#!").trim().to_string());
    }
    let trimmed = content.trim_start();
    let guess = match ext {
        "md" | "markdown" => "Markdown",
        "json" | "geojson" | "jsonc" | "json5" => "JSON",
        "yaml" | "yml" => "YAML",
        "toml" => "TOML",
        "ini" | "cfg" | "conf" => "INI / configuration",
        "csv" => "CSV (comma-separated values)",
        "tsv" => "TSV (tab-separated values)",
        "xml" | "plist" | "xsd" | "xsl" => "XML",
        "html" | "htm" | "xhtml" => "HTML",
        "srt" => "SubRip subtitles",
        "vtt" => "WebVTT subtitles",
        "ass" | "ssa" => "SubStation Alpha subtitles",
        "log" => "Log file",
        "py" => "Python source", "rs" => "Rust source", "kt" | "kts" => "Kotlin source", "java" => "Java source",
        "js" | "mjs" | "cjs" => "JavaScript source", "ts" | "tsx" => "TypeScript source", "c" | "h" => "C source",
        "cpp" | "cc" | "hpp" => "C++ source", "go" => "Go source", "sh" | "bash" | "zsh" => "Shell script",
        "sql" => "SQL", "css" => "CSS", "txt" | "text" => "",
        _ => if trimmed.starts_with("<?xml") || trimmed.starts_with('<') { "XML or HTML (by content)" }
            else if trimmed.starts_with('{') || trimmed.starts_with('[') { "JSON (by content)" }
            else { "" },
    };
    if !guess.is_empty() { sec.add("Content type", guess); }
    let g = rep.general();
    g.set("Format", "Text");
    g.add("Encoding", encoding);
    let _ = head;
    rep.push(sec);
}
