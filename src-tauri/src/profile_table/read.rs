//! A table as rows of text: from pasted cells, CSV, TSV or the first sheet of
//! an XLSX file.

use std::io::{Cursor, Read, Seek};

use calamine::{DataRef, Reader, SheetVisible, Xlsx};

pub const MAX_ROWS: usize = 10_000;
pub const MAX_COLUMNS: usize = 200;
pub const MAX_FILE_MB: u64 = 100;
/// An XLSX file is a ZIP: a small one can hold far more than it should.
const MAX_UNPACKED_BYTES: u64 = 512 * 1024 * 1024;

const SEPARATORS: [char; 4] = ['\t', ';', ',', '|'];
/// Rows that decide the separator.
const SAMPLE_ROWS: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
  /// The number the spreadsheet shows beside the row.
  pub number: usize,
  pub cells: Vec<String>,
}

fn code(code: &str) -> String {
  crate::backend_error(code)
}

pub fn too_large() -> String {
  serde_json::json!({
    "code": "TABLE_TOO_LARGE",
    "params": {
      "rows": MAX_ROWS.to_string(),
      "columns": MAX_COLUMNS.to_string(),
      "megabytes": MAX_FILE_MB.to_string(),
    }
  })
  .to_string()
}

pub fn from_file(path: &std::path::Path) -> Result<Vec<Row>, String> {
  let unreadable = |_| code("TABLE_UNREADABLE");
  let size = std::fs::metadata(path).map_err(unreadable)?.len();
  if size > MAX_FILE_MB * 1024 * 1024 {
    return Err(too_large());
  }
  from_bytes(std::fs::read(path).map_err(unreadable)?)
}

fn from_bytes(bytes: Vec<u8>) -> Result<Vec<Row>, String> {
  if bytes.starts_with(b"PK\x03\x04") {
    return from_xlsx(bytes);
  }
  // The older binary formats of spreadsheet apps.
  if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
    return Err(code("TABLE_UNREADABLE"));
  }
  from_text(&decode(bytes)?)
}

/// UTF-8, or the UTF-16 with a byte order mark that "Unicode text" exports
/// use. Another encoding is refused: a guess would garble names.
fn decode(bytes: Vec<u8>) -> Result<String, String> {
  let utf16 = |unit: fn([u8; 2]) -> u16| {
    let units: Vec<u16> = bytes[2..]
      .as_chunks::<2>()
      .0
      .iter()
      .map(|pair| unit(*pair))
      .collect();
    String::from_utf16(&units).map_err(|_| code("TABLE_ENCODING"))
  };
  match bytes.as_slice() {
    [0xFF, 0xFE, ..] => utf16(u16::from_le_bytes),
    [0xFE, 0xFF, ..] => utf16(u16::from_be_bytes),
    _ => String::from_utf8(bytes)
      .ok()
      .filter(|text| !text.contains('\0'))
      .ok_or_else(|| code("TABLE_ENCODING")),
  }
}

pub fn from_text(text: &str) -> Result<Vec<Row>, String> {
  let text = text.strip_prefix('\u{feff}').unwrap_or(text);
  let (separator, text) = match named_separator(text) {
    Some((separator, rest)) => (separator, rest),
    None => (detect_separator(text), text),
  };
  let mut rows = Vec::new();
  let mut wide = false;
  for (index, cells) in Records::new(text, separator).enumerate() {
    if cells.iter().all(|cell| cell.trim().is_empty()) {
      continue;
    }
    wide |= cells.len() > MAX_COLUMNS;
    if wide || rows.len() > MAX_ROWS {
      return Err(too_large());
    }
    rows.push(Row {
      number: index + 1,
      cells,
    });
  }
  if rows.is_empty() {
    return Err(code("TABLE_EMPTY"));
  }
  Ok(rows)
}

/// The `sep=;` line some spreadsheet apps write first.
fn named_separator(text: &str) -> Option<(char, &str)> {
  let (line, rest) = text.split_once('\n').unwrap_or((text, ""));
  let line = line.trim_end_matches('\r').trim_matches('"');
  let mut separator = line.strip_prefix("sep=")?.chars();
  match (separator.next(), separator.next()) {
    (Some(separator), None) => Some((separator, rest)),
    _ => None,
  }
}

/// The separator under which the first rows make the most regular table: the
/// one whose header reads as columns this import knows, then the one that
/// gives most rows the same width.
fn detect_separator(text: &str) -> char {
  let mut best = (',', (0, 0));
  for separator in SEPARATORS {
    let sample: Vec<Vec<String>> = Records::new(text, separator)
      .filter(|cells| cells.iter().any(|cell| !cell.trim().is_empty()))
      .take(SAMPLE_ROWS)
      .collect();
    let Some(first) = sample.first().filter(|first| first.len() > 1) else {
      continue;
    };
    let known = super::columns::known_headers(first);
    let same = sample
      .iter()
      .filter(|cells| cells.len() == first.len())
      .count();
    let score = (known, same * 1000 / sample.len());
    if score > best.1 {
      best = (separator, score);
    }
  }
  best.0
}

/// The records of separated text. A quoted cell can hold separators and line
/// breaks, with `""` for a quote. A quote that never closes is a plain
/// character, so it cannot swallow the rest of the table.
struct Records<'a> {
  rest: &'a str,
  separator: char,
  quotes: bool,
}

impl<'a> Records<'a> {
  fn new(text: &'a str, separator: char) -> Self {
    Self {
      rest: text,
      separator,
      quotes: true,
    }
  }

  /// The text of the quoted cell at the start of `rest`, and what follows its
  /// closing quote.
  fn quoted(&mut self) -> Option<String> {
    let body = self.rest.strip_prefix('"').filter(|_| self.quotes)?;
    let mut cell = String::new();
    let mut from = 0;
    while let Some(found) = body[from..].find('"') {
      let quote = from + found;
      cell.push_str(&body[from..quote]);
      from = quote + 1;
      if !body[from..].starts_with('"') {
        self.rest = &body[from..];
        return Some(cell);
      }
      cell.push('"');
      from += 1;
    }
    self.quotes = false;
    None
  }
}

impl Iterator for Records<'_> {
  type Item = Vec<String>;

  fn next(&mut self) -> Option<Self::Item> {
    if self.rest.is_empty() {
      return None;
    }
    let mut cells = Vec::new();
    loop {
      let mut cell = self.quoted().unwrap_or_default();
      let separator = self.separator;
      let end = self
        .rest
        .find([separator, '\n', '\r'])
        .unwrap_or(self.rest.len());
      cell.push_str(&self.rest[..end]);
      cells.push(cell);
      let after = &self.rest[end..];
      if let Some(next) = after.strip_prefix(separator) {
        self.rest = next;
        continue;
      }
      self.rest = after
        .strip_prefix("\r\n")
        .or_else(|| after.strip_prefix(['\n', '\r']))
        .unwrap_or("");
      return Some(cells);
    }
  }
}

fn from_xlsx(bytes: Vec<u8>) -> Result<Vec<Row>, String> {
  let unreadable = || code("TABLE_UNREADABLE");
  let mut archive =
    zip::ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(|_| unreadable())?;
  if unpacked_size(&mut archive).ok_or_else(unreadable)? > MAX_UNPACKED_BYTES {
    return Err(too_large());
  }
  let mut book: Xlsx<_> =
    calamine::open_workbook_from_rs(Cursor::new(bytes)).map_err(|_| unreadable())?;
  let sheet = book
    .sheets_metadata()
    .iter()
    .find(|sheet| sheet.visible == SheetVisible::Visible)
    .map(|sheet| sheet.name.clone())
    .ok_or_else(unreadable)?;
  // Cell by cell: one filled cell at the far corner of a sheet would make a
  // dense copy of it take all memory.
  let mut cells = book
    .worksheet_cells_reader(&sheet)
    .map_err(|_| unreadable())?;
  let mut rows: Vec<Row> = Vec::new();
  while let Some(cell) = cells.next_cell().map_err(|_| unreadable())? {
    let text = cell_text(cell.get_value());
    if text.trim().is_empty() {
      continue;
    }
    let (row, column) = cell.get_position();
    let (number, column) = (row as usize + 1, column as usize);
    if rows.last().is_none_or(|last| last.number != number) {
      rows.push(Row {
        number,
        cells: Vec::new(),
      });
    }
    if column >= MAX_COLUMNS || rows.len() > MAX_ROWS + 1 {
      return Err(too_large());
    }
    if let Some(row) = rows.last_mut() {
      row
        .cells
        .resize(row.cells.len().max(column + 1), String::new());
      row.cells[column] = text;
    }
  }
  if rows.is_empty() {
    return Err(code("TABLE_EMPTY"));
  }
  Ok(rows)
}

fn unpacked_size<R: Read + Seek>(archive: &mut zip::ZipArchive<R>) -> Option<u64> {
  (0..archive.len()).try_fold(0u64, |total, index| {
    Some(total.saturating_add(archive.by_index_raw(index).ok()?.size()))
  })
}

fn cell_text(value: &DataRef) -> String {
  match value {
    DataRef::Int(n) => n.to_string(),
    DataRef::Float(n) => n.to_string(),
    DataRef::String(text) => text.clone(),
    DataRef::SharedString(text) => (*text).to_string(),
    DataRef::Bool(value) => value.to_string(),
    DataRef::DateTime(at) => {
      let (year, month, day, hour, minute, _, _) = at.to_ymd_hms_milli();
      if (hour, minute) == (0, 0) {
        format!("{year:04}-{month:02}-{day:02}")
      } else {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
      }
    }
    DataRef::DateTimeIso(text) | DataRef::DurationIso(text) => text.clone(),
    DataRef::Error(_) | DataRef::Empty => String::new(),
  }
}

/// `rows` as CSV that a spreadsheet app opens as it was.
pub fn to_csv<'a>(rows: impl IntoIterator<Item = &'a [String]>) -> String {
  let mut out = String::from("\u{feff}");
  for row in rows {
    for (index, cell) in row.iter().enumerate() {
      if index > 0 {
        out.push(',');
      }
      if cell.contains([',', ';', '\t', '|', '"', '\n', '\r']) || cell.trim() != cell {
        out.push('"');
        out.push_str(&cell.replace('"', "\"\""));
        out.push('"');
      } else {
        out.push_str(cell);
      }
    }
    out.push_str("\r\n");
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn cells(text: &str) -> Vec<Vec<String>> {
    from_text(text)
      .unwrap()
      .into_iter()
      .map(|row| row.cells)
      .collect()
  }

  #[test]
  fn quoted_cells_hold_separators_quotes_and_line_breaks() {
    assert_eq!(
      cells("name,note\r\n\"Shop, one\",\"first\nsecond \"\"x\"\"\"\r\nB,\r\n"),
      [
        vec!["name", "note"],
        vec!["Shop, one", "first\nsecond \"x\""],
        vec!["B", ""],
      ]
    );
  }

  #[test]
  fn a_quote_that_never_closes_does_not_swallow_the_table() {
    let rows = cells("name\tnote\nA\t\"open\nB\tb\nC\tc");
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1], ["A", "\"open"]);
  }

  #[test]
  fn the_separator_comes_from_the_rows() {
    assert_eq!(cells("name;tags\nA;x, y\nB;z")[1], ["A", "x, y"]);
    assert_eq!(
      cells("A\t[{\"name\":\"a\",\"value\":\"b\"}]\nB\t[{\"name\":\"a\"}]")[0],
      ["A", "[{\"name\":\"a\",\"value\":\"b\"}]"]
    );
    assert_eq!(cells("sep=|\r\nA|b;c")[0], ["A", "b;c"]);
    assert_eq!(cells("name\nA\nB")[2], ["B"]);
  }

  #[test]
  fn a_byte_order_mark_is_not_part_of_the_first_cell() {
    assert_eq!(cells("\u{feff}name,group\nA,b")[0], ["name", "group"]);
    let mut utf16 = vec![0xFF, 0xFE];
    utf16.extend(
      "name\tgroup\nÄ\tb"
        .encode_utf16()
        .flat_map(u16::to_le_bytes),
    );
    assert_eq!(from_bytes(utf16).unwrap()[1].cells, ["Ä", "b"]);
    assert!(from_bytes(b"name\nM\xfcller".to_vec())
      .unwrap_err()
      .contains("TABLE_ENCODING"));
  }

  #[test]
  fn rows_keep_the_number_the_spreadsheet_shows() {
    let rows = from_text("name,note\n\n\"A\",\"x\ny\"\n,,\nB,\n").unwrap();
    assert_eq!(
      rows.iter().map(|row| row.number).collect::<Vec<_>>(),
      [1, 3, 5]
    );
  }

  #[test]
  fn an_empty_or_too_large_table_is_refused() {
    assert!(from_text(" \n,,\n").unwrap_err().contains("TABLE_EMPTY"));
    let many = "a\n".repeat(MAX_ROWS + 2);
    assert!(from_text(&many).unwrap_err().contains("TABLE_TOO_LARGE"));
    assert!(from_bytes(b"PK\x03\x04junk".to_vec())
      .unwrap_err()
      .contains("TABLE_UNREADABLE"));
  }

  #[test]
  fn a_saved_table_reads_back_the_same() {
    let rows = vec![
      vec!["name".to_string(), "note".to_string()],
      vec!["A, b".to_string(), " \"q\"\r\nnext ".to_string()],
    ];
    assert_eq!(cells(&to_csv(rows.iter().map(Vec::as_slice))), rows);
  }

  fn xlsx(sheet_rows: &str) -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let parts = [
      ("[Content_Types].xml", r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#.to_string()),
      ("_rels/.rels", r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.to_string()),
      ("xl/workbook.xml", r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Accounts" sheetId="1" r:id="r1"/></sheets></workbook>"#.to_string()),
      ("xl/_rels/workbook.xml.rels", r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_string()),
      ("xl/worksheets/sheet1.xml", format!(r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{sheet_rows}</sheetData></worksheet>"#)),
    ];
    for (name, body) in parts {
      zip
        .start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
      zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
  }

  #[test]
  fn an_xlsx_sheet_reads_like_a_text_table() {
    let rows = from_bytes(xlsx(
      r#"<row r="2"><c r="A2" t="inlineStr"><is><t>name</t></is></c><c r="C2" t="inlineStr"><is><t>id</t></is></c></row><row r="4"><c r="C4"><v>100200300400</v></c></row>"#,
    ))
    .unwrap();
    assert_eq!(
      rows,
      [
        Row {
          number: 2,
          cells: vec!["name".into(), String::new(), "id".into()]
        },
        Row {
          number: 4,
          cells: vec![String::new(), String::new(), "100200300400".into()]
        },
      ]
    );
    assert!(
      from_bytes(xlsx(r#"<row r="1"><c r="XFD1"><v>1</v></c></row>"#))
        .unwrap_err()
        .contains("TABLE_TOO_LARGE")
    );
  }
}
