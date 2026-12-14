//! Rich Text Format to text: groups, destinations, `\'hh` escapes in the
//! document's code page, and `\uN` Unicode escapes.

use encoding_rs::Encoding;

use super::Sink;

const SKIP_DESTINATIONS: &[&str] = &[
    "fonttbl", "colortbl", "stylesheet", "info", "pict", "object", "header", "footer", "headerl",
    "headerr", "headerf", "footerl", "footerr", "footerf", "fldinst", "themedata", "datastore",
    "xmlnstbl", "listtable", "listoverridetable", "rsidtbl", "generator", "latentstyles",
    "colorschememapping", "mmathpr", "pgdsctbl", "revtbl", "template", "bkmkstart", "bkmkend",
];

#[derive(Clone)]
struct State {
    skip: bool,
    uc: usize,
    skip_chars: usize,
}

fn codec_for(codepage: u32) -> &'static Encoding {
    let label = match codepage {
        932 => "shift_jis".to_string(),
        936 => "gbk".to_string(),
        949 => "euc-kr".to_string(),
        950 => "big5".to_string(),
        65001 => "utf-8".to_string(),
        n => format!("windows-{n}"),
    };
    Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252)
}

fn flush(pending: &mut Vec<u8>, codec: &'static Encoding, out: &mut String) {
    if pending.is_empty() {
        return;
    }
    let (text, _, _) = codec.decode(pending);
    out.push_str(&text);
    pending.clear();
}

pub fn rtf_to_text(bytes: &[u8], sink: &mut Sink) {
    let mut out = String::new();
    let mut codec: &'static Encoding = encoding_rs::WINDOWS_1252;
    let mut cur = State { skip: false, uc: 1, skip_chars: 0 };
    let mut stack: Vec<State> = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() && out.len() < 4 * 1024 * 1024 {
        let b = bytes[i];
        match b {
            b'{' => {
                flush(&mut pending, codec, &mut out);
                stack.push(cur.clone());
                i += 1;
            }
            b'}' => {
                flush(&mut pending, codec, &mut out);
                if let Some(prev) = stack.pop() {
                    cur = prev;
                }
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&next) = bytes.get(i) else { break };
                match next {
                    b'\\' | b'{' | b'}' => {
                        if !cur.skip {
                            flush(&mut pending, codec, &mut out);
                            out.push(next as char);
                        }
                        i += 1;
                    }
                    b'\'' => {
                        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
                        if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                            if !cur.skip {
                                if cur.skip_chars > 0 {
                                    cur.skip_chars -= 1;
                                } else {
                                    pending.push(v);
                                }
                            }
                        }
                        i += 3;
                    }
                    b'*' => {
                        cur.skip = true;
                        i += 1;
                    }
                    b'~' => {
                        if !cur.skip {
                            flush(&mut pending, codec, &mut out);
                            out.push(' ');
                        }
                        i += 1;
                    }
                    b'_' => {
                        if !cur.skip {
                            flush(&mut pending, codec, &mut out);
                            out.push('-');
                        }
                        i += 1;
                    }
                    b'\r' | b'\n' => {
                        if !cur.skip {
                            flush(&mut pending, codec, &mut out);
                            out.push('\n');
                        }
                        i += 1;
                    }
                    c if c.is_ascii_alphabetic() => {
                        let start = i;
                        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let word = String::from_utf8_lossy(&bytes[start..i]).to_ascii_lowercase();
                        let mut negative = false;
                        if bytes.get(i) == Some(&b'-') {
                            negative = true;
                            i += 1;
                        }
                        let num_start = i;
                        while i < bytes.len() && bytes[i].is_ascii_digit() {
                            i += 1;
                        }
                        let param: Option<i64> = std::str::from_utf8(&bytes[num_start..i])
                            .ok()
                            .and_then(|s| s.parse::<i64>().ok())
                            .map(|n| if negative { -n } else { n });
                        if bytes.get(i) == Some(&b' ') {
                            i += 1;
                        }

                        if SKIP_DESTINATIONS.contains(&word.as_str()) {
                            cur.skip = true;
                            continue;
                        }
                        if word == "ansicpg" {
                            if let Some(n) = param {
                                codec = codec_for(n as u32);
                            }
                            continue;
                        }
                        if word == "uc" {
                            cur.uc = param.unwrap_or(1).max(0) as usize;
                            continue;
                        }
                        if cur.skip {
                            continue;
                        }
                        flush(&mut pending, codec, &mut out);
                        match word.as_str() {
                            "par" | "line" | "sect" | "page" | "row" => out.push('\n'),
                            "tab" | "cell" => out.push('\t'),
                            "bullet" => out.push('\u{2022}'),
                            "endash" => out.push('\u{2013}'),
                            "emdash" => out.push('\u{2014}'),
                            "lquote" => out.push('\u{2018}'),
                            "rquote" => out.push('\u{2019}'),
                            "ldblquote" => out.push('\u{201c}'),
                            "rdblquote" => out.push('\u{201d}'),
                            "emspace" | "enspace" | "qmspace" => out.push(' '),
                            "u" => {
                                if let Some(n) = param {
                                    let code = if n < 0 { (n + 65_536) as u32 } else { n as u32 };
                                    if let Some(ch) = char::from_u32(code) {
                                        out.push(ch);
                                    }
                                    cur.skip_chars = cur.uc;
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => i += 1,
                }
            }
            b'\r' | b'\n' => i += 1,
            other => {
                if !cur.skip {
                    if cur.skip_chars > 0 {
                        cur.skip_chars -= 1;
                    } else if other < 0x80 {
                        flush(&mut pending, codec, &mut out);
                        out.push(other as char);
                    } else {
                        pending.push(other);
                    }
                }
                i += 1;
            }
        }
    }
    flush(&mut pending, codec, &mut out);

    // Tidy: trim trailing spaces and collapse runs of blank lines.
    let mut last_blank = true;
    for line in out.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            if !last_blank {
                sink.push("\n");
                last_blank = true;
            }
        } else {
            sink.line(line);
            last_blank = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(rtf: &str) -> String {
        let mut sink = Sink::new(10_000);
        rtf_to_text(rtf.as_bytes(), &mut sink);
        sink.text
    }

    #[test]
    fn plain_paragraphs_and_escapes() {
        let text = convert(r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}Hello\par Caf\'e9 \u8364? done}");
        assert_eq!(text, "Hello\nCaf\u{e9} \u{20ac} done\n");
    }

    #[test]
    fn destinations_are_skipped() {
        let text = convert(r"{\rtf1{\*\generator Word}{\colortbl;\red0;}Body}");
        assert_eq!(text, "Body\n");
    }
}
