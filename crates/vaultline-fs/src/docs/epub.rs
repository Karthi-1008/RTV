//! EPUB: read the spine in order and convert each XHTML chapter to text.

use super::xmlscan::{attr, html_to_text, Scanner, Tok};
use super::{corrupt, part_names, read_part, DocError, Sink, Zip};

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn join(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href);
    let mut parts: Vec<&str> = if href.starts_with('/') { Vec::new() } else { base.split('/').filter(|s| !s.is_empty()).collect() };
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

pub fn epub(zip: &mut Zip, sink: &mut Sink) -> Result<(), DocError> {
    let container = read_part(zip, "META-INF/container.xml").ok_or_else(|| corrupt("META-INF/container.xml is missing"))?;
    let mut opf_path = None;
    for tok in Scanner::new(&container) {
        if let Tok::Empty(n, a) | Tok::Open(n, a) = tok {
            if n == "rootfile" {
                opf_path = attr(&a, "full-path").map(str::to_string);
                break;
            }
        }
    }
    let opf_path = opf_path.ok_or_else(|| corrupt("the package file is not listed"))?;
    let opf = read_part(zip, &opf_path).ok_or_else(|| corrupt("the package file is missing"))?;
    let base = opf_path.rsplit_once('/').map(|(dir, _)| dir.to_string()).unwrap_or_default();

    let mut manifest: Vec<(String, String)> = Vec::new(); // id, href
    let mut spine: Vec<String> = Vec::new();
    let mut title = String::new();
    let mut in_title = false;
    for tok in Scanner::new(&opf) {
        match tok {
            Tok::Empty(n, a) | Tok::Open(n, a) => match n.as_str() {
                "item" => {
                    if let (Some(id), Some(href)) = (attr(&a, "id"), attr(&a, "href")) {
                        manifest.push((id.to_string(), href.to_string()));
                    }
                }
                "itemref" => {
                    if let Some(idref) = attr(&a, "idref") {
                        spine.push(idref.to_string());
                    }
                }
                "title" => in_title = title.is_empty(),
                _ => {}
            },
            Tok::Text(t) => {
                if in_title {
                    title.push_str(t.trim());
                }
            }
            Tok::Close(n) => {
                if n == "title" {
                    in_title = false;
                }
            }
        }
    }

    if !title.is_empty() {
        sink.line(&format!("# {title}"));
        sink.push("\n");
    }

    let mut chapters: Vec<String> = spine
        .iter()
        .filter_map(|idref| manifest.iter().find(|(id, _)| id == idref))
        .map(|(_, href)| join(&base, &percent_decode(href)))
        .collect();
    if chapters.is_empty() {
        let mut names: Vec<String> = part_names(zip)
            .into_iter()
            .filter(|n| n.ends_with(".xhtml") || n.ends_with(".html") || n.ends_with(".htm"))
            .collect();
        names.sort();
        chapters = names;
    }
    for chapter in chapters {
        if sink.full {
            break;
        }
        if let Some(bytes) = read_part(zip, &chapter) {
            let text = html_to_text(&bytes);
            if !text.is_empty() {
                sink.line(&text);
                sink.push("\n");
            }
        }
    }
    Ok(())
}
