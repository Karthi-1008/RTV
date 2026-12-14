//! OpenDocument text, spreadsheets and presentations (`content.xml`).

use super::ooxml::Writer;
use super::xmlscan::{attr, Scanner, Tok};
use super::{
    corrupt, excel_date, format_number, read_part, render_sheets, DocError, Sheet, Sink, Zip,
    MAX_COLS, MAX_ROWS,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Sheet,
    Slides,
}

pub fn odf(zip: &mut Zip, kind: Kind, sink: &mut Sink) -> Result<(), DocError> {
    if let Some(mime) = read_part(zip, "mimetype") {
        // An encrypted ODF keeps content.xml but scrambles it; the manifest says so.
        let _ = mime;
    }
    if let Some(manifest) = read_part(zip, "META-INF/manifest.xml") {
        if String::from_utf8_lossy(&manifest).contains("encryption-data") {
            return Err(DocError::Protected);
        }
    }
    let xml = read_part(zip, "content.xml").ok_or_else(|| corrupt("content.xml is missing"))?;
    match kind {
        Kind::Sheet => sheets(&xml, sink),
        Kind::Text | Kind::Slides => text(&xml, kind == Kind::Slides, sink),
    }
}

fn text(xml: &[u8], slides: bool, sink: &mut Sink) -> Result<(), DocError> {
    let mut w = Writer::new();
    let mut p = String::new();
    let mut in_p = false;
    let mut heading: Option<usize> = None;
    let mut list_depth = 0usize;
    let mut slide = 0usize;

    for tok in Scanner::new(xml) {
        if sink.full {
            break;
        }
        match tok {
            Tok::Open(n, a) => match n.as_str() {
                "p" | "h" => {
                    in_p = true;
                    p.clear();
                    heading = if n == "h" {
                        Some(attr(&a, "outline-level").and_then(|l| l.parse().ok()).unwrap_or(1))
                    } else {
                        None
                    };
                }
                "list" => list_depth += 1,
                "table" => w.table_depth += 1,
                "page" if slides => {
                    slide += 1;
                    sink.push("\n");
                    sink.line(&format!("\u{2500}\u{2500} Slide {slide} \u{2500}\u{2500}"));
                }
                _ => {}
            },
            Tok::Empty(n, a) => {
                if in_p {
                    match n.as_str() {
                        "tab" => p.push('\t'),
                        "line-break" => p.push('\n'),
                        "s" => {
                            let count = attr(&a, "c").and_then(|c| c.parse::<usize>().ok()).unwrap_or(1);
                            p.push_str(&" ".repeat(count.min(40)));
                        }
                        _ => {}
                    }
                }
            }
            Tok::Text(t) => {
                if in_p {
                    p.push_str(&t);
                }
            }
            Tok::Close(n) => match n.as_str() {
                "p" | "h" => {
                    in_p = false;
                    let prefix = if let Some(level) = heading.take() {
                        format!("{} ", "#".repeat(level.clamp(1, 6)))
                    } else if list_depth > 0 {
                        format!("{}\u{2022} ", "  ".repeat((list_depth - 1).min(6)))
                    } else {
                        String::new()
                    };
                    w.paragraph(sink, &p, &prefix);
                    p.clear();
                }
                "list" => list_depth = list_depth.saturating_sub(1),
                "table-cell" | "covered-table-cell" => w.end_cell(),
                "table-row" => w.end_row(sink),
                "table" => w.end_table(sink),
                _ => {}
            },
        }
    }
    Ok(())
}

fn sheets(xml: &[u8], sink: &mut Sink) -> Result<(), DocError> {
    let mut sheets: Vec<Sheet> = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut name = String::new();
    let mut more = false;

    let mut row: Vec<String> = Vec::new();
    let mut row_repeat = 1usize;
    let mut in_sheet = false;
    let mut in_p = false;
    let mut cell_text = String::new();
    let mut cell: Option<(Vec<(String, String)>, usize)> = None;

    let finish_cell = |attrs: &[(String, String)], repeat: usize, text: &str, row: &mut Vec<String>| {
        let value_type = attr(attrs, "value-type").unwrap_or("");
        let value = match value_type {
            "float" | "percentage" | "currency" => attr(attrs, "value")
                .and_then(|v| v.parse::<f64>().ok())
                .map(format_number)
                .unwrap_or_else(|| text.to_string()),
            "date" => attr(attrs, "date-value")
                .map(|d| d.trim_end_matches("T00:00:00").replace('T', " "))
                .unwrap_or_else(|| text.to_string()),
            "boolean" => attr(attrs, "boolean-value")
                .map(|b| if b == "true" { "TRUE".to_string() } else { "FALSE".to_string() })
                .unwrap_or_default(),
            "string" => attr(attrs, "string-value").map(str::to_string).unwrap_or_else(|| text.to_string()),
            _ => text.to_string(),
        };
        let repeat = if value.is_empty() { repeat.min(1) } else { repeat.min(20) };
        for _ in 0..repeat {
            if row.len() < MAX_COLS {
                row.push(value.clone());
            }
        }
    };

    for tok in Scanner::new(xml) {
        match tok {
            Tok::Open(n, a) => match n.as_str() {
                "table" => {
                    in_sheet = true;
                    name = attr(&a, "name").unwrap_or("Sheet").to_string();
                    rows = Vec::new();
                    more = false;
                }
                "table-row" if in_sheet => {
                    row = Vec::new();
                    row_repeat = attr(&a, "number-rows-repeated").and_then(|r| r.parse().ok()).unwrap_or(1);
                }
                "table-cell" if in_sheet => {
                    let repeat = attr(&a, "number-columns-repeated").and_then(|r| r.parse().ok()).unwrap_or(1);
                    cell = Some((a, repeat));
                    cell_text.clear();
                }
                "p" if cell.is_some() => {
                    in_p = true;
                    if !cell_text.is_empty() {
                        cell_text.push('\n');
                    }
                }
                _ => {}
            },
            Tok::Empty(n, a) => match n.as_str() {
                "table-cell" | "covered-table-cell" if in_sheet => {
                    let repeat = attr(&a, "number-columns-repeated").and_then(|r| r.parse().ok()).unwrap_or(1);
                    finish_cell(&a, repeat, "", &mut row);
                }
                _ => {}
            },
            Tok::Text(t) => {
                if in_p && cell.is_some() {
                    cell_text.push_str(&t);
                }
            }
            Tok::Close(n) => match n.as_str() {
                "p" => in_p = false,
                "table-cell" => {
                    if let Some((a, repeat)) = cell.take() {
                        finish_cell(&a, repeat, &cell_text, &mut row);
                    }
                }
                "table-row" if in_sheet => {
                    while row.last().map(|c| c.is_empty()).unwrap_or(false) {
                        row.pop();
                    }
                    let copies = if row.is_empty() { 1 } else { row_repeat.min(50) };
                    for _ in 0..copies {
                        if rows.len() >= MAX_ROWS {
                            more = true;
                            break;
                        }
                        rows.push(row.clone());
                    }
                }
                "table" if in_sheet => {
                    in_sheet = false;
                    while rows.last().map(|r| r.is_empty()).unwrap_or(false) {
                        rows.pop();
                    }
                    sheets.push(Sheet {
                        name: std::mem::take(&mut name),
                        rows: std::mem::take(&mut rows),
                        more_rows: more,
                    });
                }
                _ => {}
            },
        }
    }
    if sheets.is_empty() {
        return Err(corrupt("the spreadsheet has no sheets"));
    }
    // ODS date cells are already ISO strings; keep `excel_date` linked for serials in text.
    let _ = excel_date;
    render_sheets(&sheets, sink);
    Ok(())
}
