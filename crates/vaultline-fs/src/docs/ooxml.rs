//! Word, Excel and PowerPoint (Office Open XML) to text.

use std::collections::HashMap;

use super::xmlscan::{attr, Scanner, Tok};
use super::{
    column_index, corrupt, excel_date, format_number, part_names, read_part, render_sheets,
    row_index, DocError, Sheet, Sink, Zip, MAX_COLS, MAX_ROWS,
};

// --- Word -------------------------------------------------------------------

/// Paragraph and table shaping shared by DOCX and ODT.
pub(crate) struct Writer {
    pub table_depth: usize,
    row: String,
    cell: String,
    last_blank: bool,
}

impl Writer {
    pub fn new() -> Self {
        Writer {
            table_depth: 0,
            row: String::new(),
            cell: String::new(),
            last_blank: true,
        }
    }

    /// One finished paragraph. Inside a table it joins the current cell instead.
    pub fn paragraph(&mut self, sink: &mut Sink, text: &str, prefix: &str) {
        if self.table_depth > 0 {
            let t = text.trim();
            if !t.is_empty() {
                if !self.cell.is_empty() {
                    self.cell.push(' ');
                }
                self.cell.push_str(t);
            }
            return;
        }
        if text.trim().is_empty() {
            if !self.last_blank {
                sink.push("\n");
                self.last_blank = true;
            }
            return;
        }
        if !prefix.starts_with("#") && !prefix.is_empty() {
            // list item: no blank line before it
        } else if prefix.starts_with('#') && !self.last_blank {
            sink.push("\n");
        }
        sink.line(&format!("{prefix}{}", text.trim_end()));
        self.last_blank = false;
    }

    pub fn end_cell(&mut self) {
        if !self.row.is_empty() {
            self.row.push_str(" | ");
        }
        let cell = std::mem::take(&mut self.cell);
        self.row.push_str(&cell);
    }

    pub fn end_row(&mut self, sink: &mut Sink) {
        let row = std::mem::take(&mut self.row);
        let row = row.trim_end_matches([' ', '|']).to_string();
        if !row.is_empty() {
            sink.line(&row);
            self.last_blank = false;
        }
    }

    pub fn end_table(&mut self, sink: &mut Sink) {
        self.table_depth = self.table_depth.saturating_sub(1);
        if self.table_depth == 0 && !self.last_blank {
            sink.push("\n");
            self.last_blank = true;
        }
    }
}

pub fn docx(zip: &mut Zip, sink: &mut Sink) -> Result<(), DocError> {
    let xml = read_part(zip, "word/document.xml").ok_or_else(|| corrupt("word/document.xml is missing"))?;

    let mut w = Writer::new();
    let mut p = String::new();
    let mut style: Option<String> = None;
    let mut list_level: Option<usize> = None;
    let mut ilvl = 0usize;
    let mut in_t = false;

    for tok in Scanner::new(&xml) {
        if sink.full {
            break;
        }
        match tok {
            Tok::Open(name, attrs) => match name.as_str() {
                "p" => {
                    p.clear();
                    style = None;
                    list_level = None;
                    ilvl = 0;
                }
                "t" => in_t = true,
                "tbl" => w.table_depth += 1,
                "pstyle" => style = attr(&attrs, "val").map(str::to_string),
                _ => {}
            },
            Tok::Empty(name, attrs) => match name.as_str() {
                "tab" => p.push('\t'),
                "br" | "cr" => p.push('\n'),
                "pstyle" => style = attr(&attrs, "val").map(str::to_string),
                "ilvl" => ilvl = attr(&attrs, "val").and_then(|v| v.parse().ok()).unwrap_or(0),
                "numid" => {
                    if attr(&attrs, "val").map(|v| v != "0").unwrap_or(false) {
                        list_level = Some(ilvl);
                    }
                }
                _ => {}
            },
            Tok::Text(text) => {
                if in_t {
                    p.push_str(&text);
                }
            }
            Tok::Close(name) => match name.as_str() {
                "t" => in_t = false,
                "p" => {
                    let prefix = paragraph_prefix(style.as_deref(), list_level);
                    w.paragraph(sink, &p, &prefix);
                    p.clear();
                }
                "tc" => w.end_cell(),
                "tr" => w.end_row(sink),
                "tbl" => w.end_table(sink),
                _ => {}
            },
        }
    }
    Ok(())
}

fn paragraph_prefix(style: Option<&str>, list_level: Option<usize>) -> String {
    if let Some(style) = style {
        let lower = style.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("heading") {
            let level = rest.trim().parse::<usize>().unwrap_or(1).clamp(1, 6);
            return format!("{} ", "#".repeat(level));
        }
        if lower == "title" {
            return "# ".to_string();
        }
        if lower == "subtitle" {
            return "## ".to_string();
        }
    }
    // Word's built-in "List Bullet" / "List Number" styles carry their numbering in
    // the style definition, so the paragraph itself has no numPr.
    let styled_list = style
        .map(|s| s.to_ascii_lowercase().starts_with("list"))
        .unwrap_or(false);
    match list_level {
        Some(level) => format!("{}\u{2022} ", "  ".repeat(level.min(6))),
        None if styled_list => "\u{2022} ".to_string(),
        None => String::new(),
    }
}

// --- Excel ------------------------------------------------------------------

fn builtin_date_format(id: u32) -> bool {
    matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58)
}

fn custom_date_format(code: &str) -> bool {
    let mut in_quote = false;
    let mut in_bracket = false;
    for c in code.chars() {
        match c {
            '"' => in_quote = !in_quote,
            '[' if !in_quote => in_bracket = true,
            ']' if !in_quote => in_bracket = false,
            'y' | 'd' | 'h' | 's' | 'Y' | 'D' | 'H' | 'S' if !in_quote && !in_bracket => {
                return true
            }
            // `m` alone is ambiguous (month/minute) but only meaningful with the others.
            _ => {}
        }
    }
    false
}

pub fn xlsx(zip: &mut Zip, sink: &mut Sink) -> Result<(), DocError> {
    let shared = read_part(zip, "xl/sharedStrings.xml")
        .map(|xml| shared_strings(&xml))
        .unwrap_or_default();
    let date_styles = read_part(zip, "xl/styles.xml")
        .map(|xml| date_style_flags(&xml))
        .unwrap_or_default();

    let workbook = read_part(zip, "xl/workbook.xml").ok_or_else(|| corrupt("xl/workbook.xml is missing"))?;
    let mut sheet_refs: Vec<(String, String)> = Vec::new(); // (name, rId)
    for tok in Scanner::new(&workbook) {
        if let Tok::Empty(name, attrs) | Tok::Open(name, attrs) = tok {
            if name == "sheet" {
                if let (Some(n), Some(id)) = (attr(&attrs, "name"), attr(&attrs, "id")) {
                    sheet_refs.push((n.to_string(), id.to_string()));
                }
            }
        }
    }

    let mut targets: HashMap<String, String> = HashMap::new();
    if let Some(rels) = read_part(zip, "xl/_rels/workbook.xml.rels") {
        for tok in Scanner::new(&rels) {
            if let Tok::Empty(name, attrs) | Tok::Open(name, attrs) = tok {
                if name == "relationship" {
                    if let (Some(id), Some(target)) = (attr(&attrs, "id"), attr(&attrs, "target")) {
                        let full = match target.strip_prefix('/') {
                            Some(abs) => abs.to_string(),
                            None => format!("xl/{target}"),
                        };
                        targets.insert(id.to_string(), full);
                    }
                }
            }
        }
    }

    let mut sheets: Vec<Sheet> = Vec::new();
    for (index, (name, id)) in sheet_refs.iter().enumerate() {
        if sink.full {
            break;
        }
        let part = targets
            .get(id)
            .cloned()
            .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", index + 1));
        let Some(xml) = read_part(zip, &part) else { continue };
        sheets.push(parse_sheet(name, &xml, &shared, &date_styles));
    }
    if sheets.is_empty() {
        return Err(corrupt("the workbook has no readable sheets"));
    }
    render_sheets(&sheets, sink);
    Ok(())
}

fn shared_strings(xml: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_si = false;
    let mut in_t = false;
    let mut in_phonetic = false;
    for tok in Scanner::new(xml) {
        match tok {
            Tok::Open(n, _) => match n.as_str() {
                "si" => {
                    in_si = true;
                    cur.clear();
                }
                "t" => in_t = true,
                "rph" => in_phonetic = true,
                _ => {}
            },
            Tok::Text(t) => {
                if in_si && in_t && !in_phonetic {
                    cur.push_str(&t);
                }
            }
            Tok::Close(n) => match n.as_str() {
                "t" => in_t = false,
                "rph" => in_phonetic = false,
                "si" => {
                    in_si = false;
                    out.push(std::mem::take(&mut cur));
                }
                _ => {}
            },
            Tok::Empty(..) => {}
        }
    }
    out
}

/// For every cell style (`s="N"`), whether its number format is a date.
fn date_style_flags(xml: &[u8]) -> Vec<bool> {
    let mut custom: HashMap<u32, bool> = HashMap::new();
    let mut flags = Vec::new();
    let mut in_cell_xfs = false;
    for tok in Scanner::new(xml) {
        match tok {
            Tok::Empty(n, a) | Tok::Open(n, a) if n == "numfmt" => {
                if let (Some(id), Some(code)) = (
                    attr(&a, "numfmtid").and_then(|v| v.parse::<u32>().ok()),
                    attr(&a, "formatcode"),
                ) {
                    custom.insert(id, custom_date_format(code));
                }
                let _ = n;
            }
            Tok::Open(n, _) if n == "cellxfs" => in_cell_xfs = true,
            Tok::Close(n) if n == "cellxfs" => in_cell_xfs = false,
            Tok::Empty(n, a) | Tok::Open(n, a) if n == "xf" && in_cell_xfs => {
                let id = attr(&a, "numfmtid").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                flags.push(builtin_date_format(id) || custom.get(&id).copied().unwrap_or(false));
            }
            _ => {}
        }
    }
    flags
}

fn parse_sheet(name: &str, xml: &[u8], shared: &[String], date_styles: &[bool]) -> Sheet {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut more = false;

    let mut cell_ref = String::new();
    let mut cell_type = String::new();
    let mut cell_style = 0usize;
    let mut in_v = false;
    let mut in_t = false;
    let mut v = String::new();
    let mut inline = String::new();
    let mut in_cell = false;
    let mut next_row = 0usize;

    for tok in Scanner::new(xml) {
        match tok {
            Tok::Open(n, a) => match n.as_str() {
                "row" => {
                    next_row = attr(&a, "r")
                        .and_then(|r| r.parse::<usize>().ok())
                        .map(|r| r.saturating_sub(1))
                        .unwrap_or(next_row);
                }
                "c" => {
                    in_cell = true;
                    cell_ref = attr(&a, "r").unwrap_or("").to_string();
                    cell_type = attr(&a, "t").unwrap_or("n").to_string();
                    cell_style = attr(&a, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                    v.clear();
                    inline.clear();
                }
                "v" => in_v = true,
                "t" if in_cell => in_t = true,
                _ => {}
            },
            Tok::Text(t) => {
                if in_v {
                    v.push_str(&t);
                } else if in_t {
                    inline.push_str(&t);
                }
            }
            Tok::Close(n) => match n.as_str() {
                "v" => in_v = false,
                "t" => in_t = false,
                "row" => next_row += 1,
                "c" => {
                    in_cell = false;
                    let (r, c) = if cell_ref.is_empty() {
                        (next_row, 0)
                    } else {
                        (row_index(&cell_ref), column_index(&cell_ref))
                    };
                    if r >= MAX_ROWS {
                        more = true;
                        break;
                    }
                    if c >= MAX_COLS {
                        continue;
                    }
                    let value = match cell_type.as_str() {
                        "s" => v
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i).cloned())
                            .unwrap_or_default(),
                        "inlineStr" => inline.clone(),
                        "str" | "e" => v.clone(),
                        "b" => if v.trim() == "1" { "TRUE".into() } else { "FALSE".into() },
                        _ => match v.trim().parse::<f64>() {
                            Ok(num) if date_styles.get(cell_style).copied().unwrap_or(false) => {
                                excel_date(num)
                            }
                            Ok(num) => format_number(num),
                            Err(_) => v.clone(),
                        },
                    };
                    if value.is_empty() {
                        continue;
                    }
                    if rows.len() <= r {
                        rows.resize(r + 1, Vec::new());
                    }
                    if rows[r].len() <= c {
                        rows[r].resize(c + 1, String::new());
                    }
                    rows[r][c] = value;
                }
                _ => {}
            },
            Tok::Empty(..) => {}
        }
    }
    while rows.last().map(|r| r.is_empty()).unwrap_or(false) {
        rows.pop();
    }
    Sheet {
        name: name.to_string(),
        rows,
        more_rows: more,
    }
}

// --- PowerPoint ---------------------------------------------------------------

fn slide_number(name: &str, prefix: &str) -> Option<u32> {
    name.strip_prefix(prefix)?.strip_suffix(".xml")?.parse().ok()
}

pub fn pptx(zip: &mut Zip, sink: &mut Sink) -> Result<(), DocError> {
    let names = part_names(zip);
    let mut slides: Vec<u32> = names
        .iter()
        .filter_map(|n| slide_number(n, "ppt/slides/slide"))
        .collect();
    if slides.is_empty() {
        return Err(corrupt("the presentation has no slides"));
    }
    slides.sort_unstable();

    for number in slides {
        if sink.full {
            break;
        }
        sink.line(&format!("\u{2500}\u{2500} Slide {number} \u{2500}\u{2500}"));
        if let Some(xml) = read_part(zip, &format!("ppt/slides/slide{number}.xml")) {
            slide_text(&xml, sink, false);
        }
        if let Some(xml) = read_part(zip, &format!("ppt/notesSlides/notesSlide{number}.xml")) {
            let mark = sink.text.len();
            sink.line("Notes:");
            let before = sink.text.len();
            slide_text(&xml, sink, true);
            if sink.text.len() == before {
                sink.text.truncate(mark);
            }
        }
        sink.push("\n");
    }
    Ok(())
}

fn slide_text(xml: &[u8], sink: &mut Sink, skip_numbers: bool) {
    let mut p = String::new();
    let mut in_t = false;
    for tok in Scanner::new(xml) {
        if sink.full {
            return;
        }
        match tok {
            Tok::Open(n, _) => match n.as_str() {
                "p" => p.clear(),
                "t" => in_t = true,
                _ => {}
            },
            Tok::Empty(n, _) => match n.as_str() {
                "br" => p.push('\n'),
                "tab" => p.push('\t'),
                _ => {}
            },
            Tok::Text(t) => {
                if in_t {
                    p.push_str(&t);
                }
            }
            Tok::Close(n) => match n.as_str() {
                "t" => in_t = false,
                "p" => {
                    let line = p.trim();
                    let numeric = line.chars().all(|c| c.is_ascii_digit());
                    if !line.is_empty() && !(skip_numbers && numeric) {
                        sink.line(line);
                    }
                    p.clear();
                }
                _ => {}
            },
        }
    }
}
