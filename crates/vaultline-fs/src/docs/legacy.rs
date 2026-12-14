//! Office 97-2003 binary formats (.doc, .xls, .ppt): text only, best effort.

use std::path::Path;

use super::cfb::Cfb;
use super::{
    corrupt, excel_date, format_number, render_sheets, DocError, Sheet, Sink, MAX_COLS, MAX_ROWS,
};

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn cp1252(bytes: &[u8]) -> String {
    encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()
}

// --- Word ---------------------------------------------------------------------

pub fn doc(path: &Path, sink: &mut Sink) -> Result<(), DocError> {
    let cfb = Cfb::open(path)?;
    let word = cfb.stream("WordDocument").ok_or_else(|| corrupt("there is no WordDocument stream"))?;
    if u16_at(&word, 0) != Some(0xA5EC) {
        return Err(corrupt("this is not a Word 97-2003 document"));
    }
    let flags = u16_at(&word, 0x0A).unwrap_or(0);
    if flags & 0x0100 != 0 {
        return Err(DocError::Protected);
    }
    let table_name = if flags & 0x0200 != 0 { "1Table" } else { "0Table" };
    let table = cfb.stream(table_name).ok_or_else(|| corrupt("the table stream is missing"))?;

    let ccp_text = u32_at(&word, 0x4C).unwrap_or(0) as usize;
    let fc_clx = u32_at(&word, 0x1A2).unwrap_or(0) as usize;
    let lcb_clx = u32_at(&word, 0x1A6).unwrap_or(0) as usize;
    let clx = table
        .get(fc_clx..fc_clx.checked_add(lcb_clx).ok_or_else(|| corrupt("bad text table"))?)
        .ok_or_else(|| corrupt("the text table is outside the file"))?;

    // CLX: skip Prc (0x01) entries, then the Pcdt (0x02) that holds the piece table.
    let mut at = 0usize;
    let mut plc: Option<&[u8]> = None;
    while at < clx.len() {
        match clx[at] {
            1 => at += 3 + u16_at(clx, at + 1).unwrap_or(0) as usize,
            2 => {
                let len = u32_at(clx, at + 1).unwrap_or(0) as usize;
                plc = clx.get(at + 5..at + 5 + len);
                break;
            }
            _ => break,
        }
    }
    let plc = plc.ok_or_else(|| corrupt("the piece table is missing"))?;
    if plc.len() < 4 {
        return Err(corrupt("the piece table is empty"));
    }
    let pieces = (plc.len() - 4) / 12;

    let mut raw = String::new();
    let mut chars_left = if ccp_text == 0 { usize::MAX } else { ccp_text };
    for i in 0..pieces {
        let cp_start = u32_at(plc, i * 4).unwrap_or(0) as usize;
        let cp_end = u32_at(plc, (i + 1) * 4).unwrap_or(0) as usize;
        let count = cp_end.saturating_sub(cp_start).min(chars_left);
        let fc_raw = u32_at(plc, (pieces + 1) * 4 + i * 8 + 2).unwrap_or(0);
        let compressed = fc_raw & 0x4000_0000 != 0;
        let fc = (fc_raw & 0x3FFF_FFFF) as usize;
        if compressed {
            let start = fc / 2;
            if let Some(bytes) = word.get(start..start + count) {
                raw.push_str(&cp1252(bytes));
            }
        } else if let Some(bytes) = word.get(fc..fc + count * 2) {
            let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            raw.push_str(&String::from_utf16_lossy(&units));
        }
        chars_left = chars_left.saturating_sub(count);
        if chars_left == 0 || raw.len() > 8 * 1024 * 1024 {
            break;
        }
    }

    // Control characters: \r paragraph, \x07 cell/row end, \x13 field begin,
    // \x14 separator, \x15 field end (keep the result, drop the instruction).
    let mut out = String::new();
    let mut fields: Vec<bool> = Vec::new(); // true while inside the instruction part
    let mut prev_cell = false;
    for ch in raw.chars() {
        let skipping = fields.iter().any(|&in_instr| in_instr);
        match ch {
            '\u{13}' => fields.push(true),
            '\u{14}' => {
                if let Some(top) = fields.last_mut() {
                    *top = false;
                }
            }
            '\u{15}' => {
                fields.pop();
            }
            _ if skipping => {}
            '\r' | '\u{b}' | '\u{c}' => {
                out.push('\n');
                prev_cell = false;
            }
            '\u{7}' => {
                if prev_cell {
                    // second mark = end of row
                    if out.ends_with(" | ") {
                        out.truncate(out.len() - 3);
                    }
                    out.push('\n');
                    prev_cell = false;
                } else {
                    out.push_str(" | ");
                    prev_cell = true;
                }
            }
            '\t' | '\n' => {
                out.push(ch);
                prev_cell = false;
            }
            c if (c as u32) < 0x20 => {}
            c => {
                out.push(c);
                prev_cell = false;
            }
        }
    }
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
        if sink.full {
            break;
        }
    }
    Ok(())
}

// --- PowerPoint -----------------------------------------------------------------

pub fn ppt(path: &Path, sink: &mut Sink) -> Result<(), DocError> {
    let cfb = Cfb::open(path)?;
    if cfb.has_stream("EncryptedSummary") {
        return Err(DocError::Protected);
    }
    let stream = cfb
        .stream("PowerPoint Document")
        .ok_or_else(|| corrupt("there is no PowerPoint Document stream"))?;

    let mut at = 0usize;
    let mut slide = 0usize;
    while at + 8 <= stream.len() && !sink.full {
        let ver = stream[at] & 0x0F;
        let kind = u16_at(&stream, at + 2).unwrap_or(0);
        let len = u32_at(&stream, at + 4).unwrap_or(0) as usize;
        if ver == 0x0F {
            if kind == 0x03EE {
                slide += 1;
                sink.push("\n");
                sink.line(&format!("\u{2500}\u{2500} Slide {slide} \u{2500}\u{2500}"));
            }
            at += 8; // descend into containers
            continue;
        }
        let body = stream.get(at + 8..(at + 8).saturating_add(len));
        if let Some(body) = body {
            let text = match kind {
                0x0FA0 => {
                    let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    Some(String::from_utf16_lossy(&units))
                }
                0x0FA8 => Some(cp1252(body)),
                _ => None,
            };
            if let Some(text) = text {
                for line in text.split(['\r', '\u{b}', '\n']) {
                    let line = line.trim();
                    if !line.is_empty() {
                        sink.line(line);
                    }
                }
            }
        }
        at = at.saturating_add(8).saturating_add(len);
    }
    Ok(())
}

// --- Excel (BIFF8) ----------------------------------------------------------------

struct SstReader<'a> {
    segs: &'a [Vec<u8>],
    si: usize,
    pos: usize,
}

impl SstReader<'_> {
    fn cur(&self) -> Option<&[u8]> {
        self.segs.get(self.si).map(|s| s.as_slice())
    }

    fn advance_if_empty(&mut self) {
        while let Some(seg) = self.cur() {
            if self.pos >= seg.len() {
                self.si += 1;
                self.pos = 0;
            } else {
                break;
            }
        }
    }

    fn u8(&mut self) -> Option<u8> {
        self.advance_if_empty();
        let v = *self.cur()?.get(self.pos)?;
        self.pos += 1;
        Some(v)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.u8()?, self.u8()?]))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes([self.u8()?, self.u8()?, self.u8()?, self.u8()?]))
    }

    fn skip(&mut self, mut n: usize) {
        while n > 0 {
            self.advance_if_empty();
            let Some(seg) = self.cur() else { return };
            let take = (seg.len() - self.pos).min(n);
            self.pos += take;
            n -= take;
        }
    }

    /// One Unicode string as stored in the shared string table, with the
    /// "continued string" flag byte that Excel re-inserts after a CONTINUE.
    fn string(&mut self) -> Option<String> {
        let cch = self.u16()? as usize;
        let flags = self.u8()?;
        let mut wide = flags & 1 != 0;
        let rich = flags & 8 != 0;
        let ext = flags & 4 != 0;
        let runs = if rich { self.u16()? as usize } else { 0 };
        let ext_len = if ext { self.u32()? as usize } else { 0 };

        let mut out = String::new();
        let mut left = cch;
        while left > 0 {
            if self.pos >= self.cur()?.len() {
                // Next segment begins with a fresh flag byte for the rest of the characters.
                self.si += 1;
                self.pos = 0;
                wide = self.u8()? & 1 != 0;
            }
            let seg = self.cur()?;
            let available = seg.len() - self.pos;
            let unit = if wide { 2 } else { 1 };
            let take = left.min(available / unit);
            if take == 0 {
                // an odd byte at the end of a segment: skip it and continue next segment
                self.pos = seg.len();
                continue;
            }
            let bytes = &seg[self.pos..self.pos + take * unit];
            if wide {
                let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                out.push_str(&String::from_utf16_lossy(&units));
            } else {
                // Compressed UTF-16: the low byte only, i.e. Latin-1.
                out.extend(bytes.iter().map(|&b| b as char));
            }
            self.pos += take * unit;
            left -= take;
        }
        self.skip(runs * 4 + ext_len);
        Some(out)
    }
}

fn rk_value(rk: u32) -> f64 {
    let mut v = if rk & 2 != 0 {
        ((rk as i32) >> 2) as f64
    } else {
        f64::from_bits(((rk & 0xFFFF_FFFC) as u64) << 32)
    };
    if rk & 1 != 0 {
        v /= 100.0;
    }
    v
}

fn biff_string(data: &[u8], at: usize, wide_len: bool) -> Option<String> {
    let (cch, mut pos) = if wide_len {
        (u16_at(data, at)? as usize, at + 2)
    } else {
        (*data.get(at)? as usize, at + 1)
    };
    let flags = *data.get(pos)?;
    pos += 1;
    if flags & 1 != 0 {
        let bytes = data.get(pos..pos + cch * 2)?;
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(String::from_utf16_lossy(&units))
    } else {
        Some(data.get(pos..pos + cch)?.iter().map(|&b| b as char).collect())
    }
}

fn builtin_date(id: u16) -> bool {
    matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58)
}

fn custom_date(code: &str) -> bool {
    let mut in_quote = false;
    let mut in_bracket = false;
    for c in code.chars() {
        match c {
            '"' => in_quote = !in_quote,
            '[' if !in_quote => in_bracket = true,
            ']' if !in_quote => in_bracket = false,
            'y' | 'd' | 'h' | 's' | 'Y' | 'D' | 'H' | 'S' if !in_quote && !in_bracket => return true,
            _ => {}
        }
    }
    false
}

pub fn xls(path: &Path, sink: &mut Sink) -> Result<(), DocError> {
    let cfb = Cfb::open(path)?;
    let book = cfb
        .stream("Workbook")
        .or_else(|| cfb.stream("Book"))
        .ok_or_else(|| corrupt("there is no Workbook stream (an Excel 5.0 file?)"))?;

    // Pass 1: records of the global substream (sheet list, shared strings, formats).
    struct SheetInfo {
        name: String,
        offset: usize,
    }
    let mut sheet_infos: Vec<SheetInfo> = Vec::new();
    let mut sst_segments: Vec<Vec<u8>> = Vec::new();
    let mut xf_formats: Vec<u16> = Vec::new();
    let mut custom_formats: std::collections::HashMap<u16, bool> = std::collections::HashMap::new();

    let mut at = 0usize;
    let mut in_sst = false;
    let mut depth = 0usize;
    while at + 4 <= book.len() {
        let kind = u16_at(&book, at).unwrap_or(0);
        let len = u16_at(&book, at + 2).unwrap_or(0) as usize;
        let Some(data) = book.get(at + 4..at + 4 + len) else { break };
        match kind {
            0x0809 => {
                depth += 1;
                if depth > 1 {
                    break; // first sheet BOF: the global substream is over
                }
            }
            0x002F => return Err(DocError::Protected), // FILEPASS
            0x0085 => {
                if let (Some(offset), Some(name)) = (u32_at(data, 0), biff_string(data, 6, false)) {
                    sheet_infos.push(SheetInfo { name, offset: offset as usize });
                }
            }
            0x00FC => {
                in_sst = true;
                sst_segments.clear();
                sst_segments.push(data.get(8..).unwrap_or(&[]).to_vec());
            }
            0x003C if in_sst => sst_segments.push(data.to_vec()),
            0x00E0 => {
                xf_formats.push(u16_at(data, 2).unwrap_or(0));
                in_sst = false;
            }
            0x041E => {
                if let (Some(id), Some(code)) = (u16_at(data, 0), biff_string(data, 2, true)) {
                    custom_formats.insert(id, custom_date(&code));
                }
                in_sst = false;
            }
            0x000A => break,
            _ => in_sst = false,
        }
        at += 4 + len;
    }

    let mut shared: Vec<String> = Vec::new();
    if !sst_segments.is_empty() {
        let mut reader = SstReader { segs: &sst_segments, si: 0, pos: 0 };
        while let Some(s) = reader.string() {
            shared.push(s);
            if shared.len() > 200_000 {
                break;
            }
        }
    }

    let is_date = |xf: u16| -> bool {
        let id = xf_formats.get(xf as usize).copied().unwrap_or(0);
        builtin_date(id) || custom_formats.get(&id).copied().unwrap_or(false)
    };
    let number = |value: f64, xf: u16| -> String {
        if is_date(xf) { excel_date(value) } else { format_number(value) }
    };

    // Pass 2: each worksheet substream.
    let mut sheets: Vec<Sheet> = Vec::new();
    for info in &sheet_infos {
        if sink.full {
            break;
        }
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut more = false;
        let put = |r: usize, c: usize, value: String, rows: &mut Vec<Vec<String>>, more: &mut bool| {
            if r >= MAX_ROWS {
                *more = true;
                return;
            }
            if c >= MAX_COLS || value.is_empty() {
                return;
            }
            if rows.len() <= r {
                rows.resize(r + 1, Vec::new());
            }
            if rows[r].len() <= c {
                rows[r].resize(c + 1, String::new());
            }
            rows[r][c] = value;
        };

        let mut at = info.offset;
        let mut pending_formula: Option<(usize, usize)> = None;
        let mut first = true;
        while at + 4 <= book.len() {
            let kind = u16_at(&book, at).unwrap_or(0);
            let len = u16_at(&book, at + 2).unwrap_or(0) as usize;
            let Some(data) = book.get(at + 4..at + 4 + len) else { break };
            at += 4 + len;
            if kind == 0x0809 {
                if !first {
                    break;
                }
                first = false;
                continue;
            }
            if kind == 0x000A {
                break;
            }
            let row = u16_at(data, 0).unwrap_or(0) as usize;
            let col = u16_at(data, 2).unwrap_or(0) as usize;
            let xf = u16_at(data, 4).unwrap_or(0);
            match kind {
                0x00FD => {
                    let idx = u32_at(data, 6).unwrap_or(0) as usize;
                    if let Some(s) = shared.get(idx) {
                        put(row, col, s.clone(), &mut rows, &mut more);
                    }
                }
                0x0204 => {
                    if let Some(s) = biff_string(data, 6, true) {
                        put(row, col, s, &mut rows, &mut more);
                    }
                }
                0x0203 => {
                    if let Some(bytes) = data.get(6..14) {
                        let v = f64::from_le_bytes(bytes.try_into().unwrap_or([0; 8]));
                        put(row, col, number(v, xf), &mut rows, &mut more);
                    }
                }
                0x027E => {
                    if let Some(rk) = u32_at(data, 6) {
                        put(row, col, number(rk_value(rk), xf), &mut rows, &mut more);
                    }
                }
                0x00BD => {
                    // MULRK: row, first col, then (xf, rk) pairs, then last col.
                    let mut pos = 4;
                    let mut c = col;
                    while pos + 6 <= data.len().saturating_sub(2) {
                        let xf = u16_at(data, pos).unwrap_or(0);
                        let rk = u32_at(data, pos + 2).unwrap_or(0);
                        put(row, c, number(rk_value(rk), xf), &mut rows, &mut more);
                        pos += 6;
                        c += 1;
                    }
                }
                0x0205 => {
                    if data.get(7) == Some(&0) {
                        let v = if data.get(6) == Some(&0) { "FALSE" } else { "TRUE" };
                        put(row, col, v.to_string(), &mut rows, &mut more);
                    }
                }
                0x0006 => {
                    // FORMULA: 8 bytes of cached result at offset 6.
                    if let Some(res) = data.get(6..14) {
                        if res[6] == 0xFF && res[7] == 0xFF {
                            if res[0] == 0 {
                                pending_formula = Some((row, col)); // string follows in a STRING record
                            }
                        } else {
                            let v = f64::from_le_bytes(res.try_into().unwrap_or([0; 8]));
                            put(row, col, number(v, xf), &mut rows, &mut more);
                        }
                    }
                }
                0x0207 => {
                    if let Some((r, c)) = pending_formula.take() {
                        if let Some(s) = biff_string(data, 0, true) {
                            put(r, c, s, &mut rows, &mut more);
                        }
                    }
                }
                _ => {}
            }
        }
        while rows.last().map(|r| r.is_empty()).unwrap_or(false) {
            rows.pop();
        }
        sheets.push(Sheet { name: info.name.clone(), rows, more_rows: more });
    }
    if sheets.is_empty() {
        return Err(corrupt("the workbook has no sheets"));
    }
    render_sheets(&sheets, sink);
    Ok(())
}
