//! A small, lenient tag scanner shared by every converter that reads markup:
//! OOXML and ODF parts (strict XML) and HTML/XHTML (loose). It never fails:
//! malformed input simply yields fewer tokens, which is the right behaviour for
//! a preview. Names are reduced to lowercase local names (`w:p` -> `p`,
//! `table:number-rows-repeated` -> `number-rows-repeated`), so callers match on
//! plain lowercase strings.

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Open(String, Vec<(String, String)>),
    Empty(String, Vec<(String, String)>),
    Close(String),
    Text(String),
}

pub fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

pub struct Scanner<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Scanner<'a> {
    pub fn new(s: &'a [u8]) -> Self {
        Scanner { s, i: 0 }
    }

    /// Jumps past `</name>` (used for `<script>` / `<style>` whose body is not markup).
    pub fn skip_raw(&mut self, name: &str) {
        let needle = format!("</{name}");
        let hay = &self.s[self.i..];
        let lower: Vec<u8> = hay.iter().map(|b| b.to_ascii_lowercase()).collect();
        match find(&lower, needle.as_bytes()) {
            Some(at) => {
                self.i += at;
                while self.i < self.s.len() && self.s[self.i] != b'>' {
                    self.i += 1;
                }
                self.i = (self.i + 1).min(self.s.len());
            }
            None => self.i = self.s.len(),
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

fn local_lower(name: &str) -> String {
    let local = name.rsplit(':').next().unwrap_or(name);
    local.to_ascii_lowercase()
}

impl Iterator for Scanner<'_> {
    type Item = Tok;

    fn next(&mut self) -> Option<Tok> {
        loop {
            if self.i >= self.s.len() {
                return None;
            }
            if self.s[self.i] != b'<' {
                let start = self.i;
                while self.i < self.s.len() && self.s[self.i] != b'<' {
                    self.i += 1;
                }
                let raw = String::from_utf8_lossy(&self.s[start..self.i]);
                return Some(Tok::Text(unescape(&raw)));
            }

            let rest = &self.s[self.i..];
            if rest.starts_with(b"<!--") {
                match find(rest, b"-->") {
                    Some(at) => self.i += at + 3,
                    None => self.i = self.s.len(),
                }
                continue;
            }
            if rest.starts_with(b"<![CDATA[") {
                let body = &rest[9..];
                let (text, advance) = match find(body, b"]]>") {
                    Some(at) => (&body[..at], 9 + at + 3),
                    None => (body, rest.len()),
                };
                let text = String::from_utf8_lossy(text).into_owned();
                self.i += advance;
                return Some(Tok::Text(text));
            }
            if rest.starts_with(b"<?") || rest.starts_with(b"<!") {
                while self.i < self.s.len() && self.s[self.i] != b'>' {
                    self.i += 1;
                }
                self.i = (self.i + 1).min(self.s.len());
                continue;
            }

            // An ordinary tag.
            self.i += 1;
            let closing = self.s.get(self.i) == Some(&b'/');
            if closing {
                self.i += 1;
            }
            let name_start = self.i;
            while self.i < self.s.len()
                && !self.s[self.i].is_ascii_whitespace()
                && self.s[self.i] != b'/'
                && self.s[self.i] != b'>'
            {
                self.i += 1;
            }
            let name = local_lower(&String::from_utf8_lossy(&self.s[name_start..self.i]));

            let mut attrs: Vec<(String, String)> = Vec::new();
            let mut self_closing = false;
            loop {
                while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                    self.i += 1;
                }
                if self.i >= self.s.len() {
                    break;
                }
                match self.s[self.i] {
                    b'>' => {
                        self.i += 1;
                        break;
                    }
                    b'/' => {
                        self_closing = true;
                        self.i += 1;
                        continue;
                    }
                    _ => {}
                }
                let key_start = self.i;
                while self.i < self.s.len()
                    && !self.s[self.i].is_ascii_whitespace()
                    && !matches!(self.s[self.i], b'=' | b'>' | b'/')
                {
                    self.i += 1;
                }
                let key = local_lower(&String::from_utf8_lossy(&self.s[key_start..self.i]));
                while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                    self.i += 1;
                }
                let mut value = String::new();
                if self.s.get(self.i) == Some(&b'=') {
                    self.i += 1;
                    while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                        self.i += 1;
                    }
                    match self.s.get(self.i) {
                        Some(&q) if q == b'"' || q == b'\'' => {
                            self.i += 1;
                            let v_start = self.i;
                            while self.i < self.s.len() && self.s[self.i] != q {
                                self.i += 1;
                            }
                            value = unescape(&String::from_utf8_lossy(&self.s[v_start..self.i]));
                            self.i = (self.i + 1).min(self.s.len());
                        }
                        _ => {
                            let v_start = self.i;
                            while self.i < self.s.len()
                                && !self.s[self.i].is_ascii_whitespace()
                                && self.s[self.i] != b'>'
                                && !(self.s[self.i] == b'/' && self.s.get(self.i + 1) == Some(&b'>'))
                            {
                                self.i += 1;
                            }
                            value = unescape(&String::from_utf8_lossy(&self.s[v_start..self.i]));
                        }
                    }
                }
                if !key.is_empty() {
                    attrs.push((key, value));
                }
            }

            if name.is_empty() {
                continue;
            }
            return Some(if closing {
                Tok::Close(name)
            } else if self_closing {
                Tok::Empty(name, attrs)
            } else {
                Tok::Open(name, attrs)
            });
        }
    }
}

pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let replacement: Option<String> = match entity {
            "amp" => Some("&".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "quot" => Some("\"".into()),
            "apos" => Some("'".into()),
            "nbsp" => Some(" ".into()),
            "ndash" => Some("\u{2013}".into()),
            "mdash" => Some("\u{2014}".into()),
            "hellip" => Some("\u{2026}".into()),
            "copy" => Some("\u{a9}".into()),
            "reg" => Some("\u{ae}".into()),
            "laquo" => Some("\u{ab}".into()),
            "raquo" => Some("\u{bb}".into()),
            "ldquo" => Some("\u{201c}".into()),
            "rdquo" => Some("\u{201d}".into()),
            "lsquo" => Some("\u{2018}".into()),
            "rsquo" => Some("\u{2019}".into()),
            "bull" => Some("\u{2022}".into()),
            "middot" => Some("\u{b7}".into()),
            "euro" => Some("\u{20ac}".into()),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
            e if e.starts_with('#') => e[1..]
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
            _ => None,
        };
        match replacement {
            Some(r) => {
                out.push_str(&r);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn ensure_breaks(out: &mut String, n: usize) {
    if out.is_empty() {
        return;
    }
    let have = out.chars().rev().take_while(|&c| c == '\n').count();
    for _ in have..n {
        out.push('\n');
    }
}

/// Readable text from HTML / XHTML: headings become `# Title`, list items get a
/// bullet, table cells are separated by ` | `, scripts, styles and the head are
/// dropped, and whitespace is collapsed the way a browser would.
pub fn html_to_text(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut scanner = Scanner::new(bytes);
    let mut in_pre = false;
    while let Some(tok) = scanner.next() {
        let is_open = matches!(tok, Tok::Open(..));
        match tok {
            Tok::Open(name, _) | Tok::Empty(name, _) => match name.as_str() {
                "script" | "style" | "head" | "noscript" | "template" => {
                    if is_open {
                        scanner.skip_raw(&name);
                    }
                }
                "br" => out.push('\n'),
                "hr" => {
                    ensure_breaks(&mut out, 1);
                    out.push_str("\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\n");
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    ensure_breaks(&mut out, 2);
                    let level = name[1..].parse::<usize>().unwrap_or(1);
                    out.push_str(&"#".repeat(level));
                    out.push(' ');
                }
                "p" | "div" | "section" | "article" | "blockquote" | "ul" | "ol" | "table"
                | "figure" | "dl" | "main" | "aside" | "nav" | "form" => {
                    ensure_breaks(&mut out, if name == "div" { 1 } else { 2 });
                }
                "li" | "tr" | "dt" | "dd" => {
                    ensure_breaks(&mut out, 1);
                    if name == "li" {
                        out.push_str("\u{2022} ");
                    }
                }
                "td" | "th" => {
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push_str(" | ");
                    }
                }
                "pre" => {
                    ensure_breaks(&mut out, 2);
                    in_pre = true;
                }
                _ => {}
            },
            Tok::Close(name) => match name.as_str() {
                "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "table" | "ul"
                | "ol" | "figure" | "dl" => ensure_breaks(&mut out, 2),
                "div" | "li" | "tr" | "dt" | "dd" | "section" | "article" => {
                    ensure_breaks(&mut out, 1)
                }
                "pre" => {
                    in_pre = false;
                    ensure_breaks(&mut out, 2);
                }
                _ => {}
            },
            Tok::Text(text) => {
                if in_pre {
                    out.push_str(&text);
                } else {
                    for c in text.chars() {
                        if c.is_whitespace() {
                            if !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\n') {
                                out.push(' ');
                            }
                        } else {
                            out.push(c);
                        }
                    }
                }
            }
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_ooxml_style_markup() {
        let toks: Vec<Tok> =
            Scanner::new(br#"<w:p><w:r><w:t>Hi &amp; bye</w:t></w:r><w:tab/></w:p>"#).collect();
        assert_eq!(toks[0], Tok::Open("p".into(), vec![]));
        assert_eq!(toks[3], Tok::Text("Hi & bye".into()));
        assert_eq!(toks[6], Tok::Empty("tab".into(), vec![]));
    }

    #[test]
    fn reads_attributes_with_prefixes() {
        let toks: Vec<Tok> = Scanner::new(br#"<c r="B2" t='s' s=3/>"#).collect();
        match &toks[0] {
            Tok::Empty(name, attrs) => {
                assert_eq!(name, "c");
                assert_eq!(attr(attrs, "r"), Some("B2"));
                assert_eq!(attr(attrs, "t"), Some("s"));
                assert_eq!(attr(attrs, "s"), Some("3"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn html_becomes_readable_text() {
        let html = b"<html><head><title>x</title></head><body><h1>Title</h1><p>One  two\n three</p><ul><li>a</li><li>b</li></ul><script>if (1<2) {}</script></body></html>";
        let text = html_to_text(html);
        assert_eq!(text, "# Title\n\nOne two three\n\n\u{2022} a\n\u{2022} b");
    }

    #[test]
    fn numeric_entities_decode() {
        assert_eq!(unescape("&#65;&#x42;&bogus;"), "AB&bogus;");
    }
}
