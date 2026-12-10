//! A minimal XLSX reader (design §7.1): an XLSX file is a zip of XML parts. This reads the
//! workbook's sheet names, their relationships, the shared strings and one sheet's cells, each
//! through a streaming XML reader. Formulas, styles and number formats are not interpreted: a cell
//! is its text, or its stored number as written.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::{BytesRef, BytesStart, Event};

/// Largest uncompressed part read, so a crafted file cannot inflate without bound.
const MAX_PART_BYTES: u64 = 64 * 1024 * 1024;

/// Most rows read from one sheet. A year of LinkedIn's export lists a few hundred posts; a sheet
/// past this is refused, which keeps an import within the memory budget.
pub const MAX_ROWS: usize = 20_000;

/// A sheet's rows; each row holds its cells by column (`None` for an empty cell).
pub type Rows = Vec<Vec<Option<String>>>;

pub struct Workbook<R: Read + Seek = BufReader<File>> {
    zip: zip::ZipArchive<R>,
    /// Sheet names and their part paths, in workbook order.
    sheets: Vec<(String, String)>,
    shared: Vec<String>,
}

impl Workbook<BufReader<File>> {
    pub fn open(path: &Path) -> Result<Self, String> {
        let f = File::open(path).map_err(|e| format!("cannot open the file: {e}"))?;
        Workbook::from_reader(BufReader::new(f))
    }
}

impl<R: Read + Seek> Workbook<R> {
    pub fn from_reader(r: R) -> Result<Self, String> {
        let mut zip = zip::ZipArchive::new(r)
            .map_err(|_| "the file is not an XLSX workbook (not a zip archive)".to_string())?;
        let workbook = read_part(&mut zip, "xl/workbook.xml")?
            .ok_or("the file is not an XLSX workbook (xl/workbook.xml is missing)")?;
        let rels = read_part(&mut zip, "xl/_rels/workbook.xml.rels")?.unwrap_or_default();
        let targets = relationships(&rels)?;
        let mut sheets = vec![];
        for (name, rid) in sheet_entries(&workbook)? {
            let Some(target) = targets.get(&rid) else { continue };
            let path = match target.strip_prefix('/') {
                Some(abs) => abs.to_string(),
                None => format!("xl/{target}"),
            };
            sheets.push((name, path));
        }
        let shared = match part_reader(&mut zip, "xl/sharedStrings.xml")? {
            Some(r) => shared_strings(r)?,
            None => vec![],
        };
        Ok(Workbook { zip, sheets, shared })
    }

    pub fn sheet_names(&self) -> Vec<String> {
        self.sheets.iter().map(|(n, _)| n.clone()).collect()
    }

    /// The rows of the sheet named `name` (compared without case), or `None` without that sheet.
    pub fn sheet(&mut self, name: &str) -> Result<Option<Rows>, String> {
        let Some((_, path)) = self.sheets.iter().find(|(n, _)| n.trim().eq_ignore_ascii_case(name.trim()))
        else {
            return Ok(None);
        };
        let path = path.clone();
        let shared = &self.shared;
        let r = part_reader(&mut self.zip, &path)?
            .ok_or_else(|| format!("the sheet {name} has no part {path}"))?;
        sheet_rows(r, shared).map(Some)
    }
}

fn read_part<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Result<Option<Vec<u8>>, String> {
    let file = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(format!("cannot read {name}: {e}")),
    };
    let mut out = Vec::new();
    file.take(MAX_PART_BYTES + 1).read_to_end(&mut out).map_err(|e| format!("cannot read {name}: {e}"))?;
    if out.len() as u64 > MAX_PART_BYTES {
        return Err(format!("{name} is larger than Sendcast reads"));
    }
    Ok(Some(out))
}

/// A part read as it is inflated, never held whole: a sheet of a 10 MB file can be ten times
/// larger unpacked. A part whose stated size is over the limit is refused, and reading stops at
/// the limit whatever the stated size.
fn part_reader<'a, R: Read + Seek>(
    zip: &'a mut zip::ZipArchive<R>,
    name: &str,
) -> Result<Option<BufReader<std::io::Take<zip::read::ZipFile<'a, R>>>>, String> {
    let file = match zip.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(format!("cannot read {name}: {e}")),
    };
    if file.size() > MAX_PART_BYTES {
        return Err(format!("{name} is larger than Sendcast reads"));
    }
    Ok(Some(BufReader::new(file.take(MAX_PART_BYTES))))
}

fn attr(e: &BytesStart, key: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key || a.key.local_name().as_ref() == key)
        .and_then(|a| a.normalized_value(quick_xml::XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))
}

fn entity(r: &BytesRef) -> String {
    if let Ok(Some(c)) = r.resolve_char_ref() {
        return c.to_string();
    }
    match r.clone().into_inner().as_ref() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
    .to_string()
}

fn xml_err(part: &str, e: impl std::fmt::Display) -> String {
    format!("{part} is not readable XML: {e}")
}

/// `(sheet name, relationship id)` in workbook order.
fn sheet_entries(xml: &[u8]) -> Result<Vec<(String, String)>, String> {
    let mut r = Reader::from_reader(xml);
    let mut buf = vec![];
    let mut out = vec![];
    loop {
        match r.read_event_into(&mut buf).map_err(|e| xml_err("the workbook", e))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "sheet" => {
                if let (Some(name), Some(id)) =
                    (attr(&e, "name"), attr(&e, "r:id").or_else(|| attr(&e, "id")))
                {
                    out.push((name, id));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

fn relationships(xml: &[u8]) -> Result<HashMap<String, String>, String> {
    let mut r = Reader::from_reader(xml);
    let mut buf = vec![];
    let mut out = HashMap::new();
    loop {
        match r.read_event_into(&mut buf).map_err(|e| xml_err("the workbook relationships", e))? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "Relationship" => {
                if let (Some(id), Some(target)) = (attr(&e, "Id"), attr(&e, "Target")) {
                    out.insert(id, target);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// The shared strings, each the concatenation of its text runs (phonetic runs left out).
fn shared_strings(xml: impl std::io::BufRead) -> Result<Vec<String>, String> {
    let mut r = Reader::from_reader(xml);
    let mut buf = vec![];
    let mut out = vec![];
    let mut current: Option<String> = None;
    let (mut in_t, mut in_phonetic) = (false, false);
    loop {
        match r.read_event_into(&mut buf).map_err(|e| xml_err("the shared strings", e))? {
            Event::Start(e) => match e.local_name().as_ref() {
                "si" => current = Some(String::new()),
                "t" => in_t = true,
                "rPh" => in_phonetic = true,
                _ => {}
            },
            Event::Empty(e) if e.local_name().as_ref() == "si" => out.push(String::new()),
            Event::End(e) => match e.local_name().as_ref() {
                "si" => out.push(current.take().unwrap_or_default()),
                "t" => in_t = false,
                "rPh" => in_phonetic = false,
                _ => {}
            },
            Event::Text(t) if in_t && !in_phonetic => {
                if let Some(c) = current.as_mut() {
                    c.push_str(&t.into_inner());
                }
            }
            Event::GeneralRef(g) if in_t && !in_phonetic => {
                if let Some(c) = current.as_mut() {
                    c.push_str(&entity(&g));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(out)
}

/// The zero-based column of a cell reference such as `C12`.
fn column(reference: &str) -> Option<usize> {
    let letters: String = reference.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    if letters.is_empty() {
        return None;
    }
    let mut n = 0usize;
    for c in letters.chars() {
        n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    Some(n - 1)
}

fn sheet_rows(xml: impl std::io::BufRead, shared: &[String]) -> Result<Rows, String> {
    let mut r = Reader::from_reader(xml);
    let mut buf = vec![];
    let mut rows: Rows = vec![];
    let mut row: Vec<Option<String>> = vec![];
    let mut row_index: Option<usize> = None;
    // The cell being read: column, type, text so far.
    let mut cell: Option<(usize, String, String)> = None;
    let mut in_value = false;
    loop {
        match r.read_event_into(&mut buf).map_err(|e| xml_err("a sheet", e))? {
            Event::Start(e) => match e.local_name().as_ref() {
                "row" => {
                    row = vec![];
                    row_index =
                        attr(&e, "r").and_then(|v| v.parse::<usize>().ok()).map(|n| n.saturating_sub(1));
                }
                "c" => {
                    let col = attr(&e, "r").as_deref().and_then(column).unwrap_or(row.len());
                    cell = Some((col, attr(&e, "t").unwrap_or_default(), String::new()));
                }
                "v" | "t" => in_value = true,
                _ => {}
            },
            Event::Empty(e) => match e.local_name().as_ref() {
                "row" => {
                    let at = attr(&e, "r").and_then(|v| v.parse::<usize>().ok()).map(|n| n.saturating_sub(1));
                    place_row(&mut rows, at, vec![])?;
                }
                "c" => {} // an empty cell
                _ => {}
            },
            Event::Text(t) if in_value => {
                if let Some((_, _, text)) = cell.as_mut() {
                    text.push_str(&t.into_inner());
                }
            }
            Event::GeneralRef(g) if in_value => {
                if let Some((_, _, text)) = cell.as_mut() {
                    text.push_str(&entity(&g));
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                "v" | "t" => in_value = false,
                "c" => {
                    if let Some((col, kind, text)) = cell.take() {
                        let value = match kind.as_str() {
                            "s" => text.trim().parse::<usize>().ok().and_then(|i| shared.get(i).cloned()),
                            _ => Some(text),
                        }
                        .filter(|v| !v.is_empty());
                        if row.len() <= col {
                            row.resize(col + 1, None);
                        }
                        row[col] = value;
                    }
                }
                "row" => place_row(&mut rows, row_index.take(), std::mem::take(&mut row))?,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(rows)
}

/// Put a row at its stated position, so skipped rows stay as empty rows.
fn place_row(rows: &mut Rows, at: Option<usize>, row: Vec<Option<String>>) -> Result<(), String> {
    if at.unwrap_or(rows.len()) >= MAX_ROWS {
        return Err(format!("a sheet has more than {MAX_ROWS} rows, more than a LinkedIn export holds"));
    }
    match at {
        Some(i) if i >= rows.len() => {
            rows.resize(i, vec![]);
            rows.push(row);
        }
        Some(i) => rows[i] = row,
        None => rows.push(row),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Workbook {
        Workbook::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/linkedin-export.xlsx"))
            .unwrap()
    }

    #[test]
    fn a_sheet_past_the_row_limit_is_refused() {
        let mut xml = String::from("<worksheet><sheetData>");
        for _ in 0..=MAX_ROWS {
            xml.push_str("<row><c><v>1</v></c></row>");
        }
        xml.push_str("</sheetData></worksheet>");
        let e = sheet_rows(xml.as_bytes(), &[]).unwrap_err();
        assert!(e.contains("more than 20000 rows"), "{e}");
        // An explicit row number past the limit is refused too, without filling the gap.
        let e = sheet_rows(&b"<worksheet><sheetData><row r=\"999999\"/></sheetData></worksheet>"[..], &[])
            .unwrap_err();
        assert!(e.contains("rows"), "{e}");
    }

    #[test]
    fn reads_sheet_names_in_order() {
        let wb = fixture();
        assert_eq!(
            wb.sheet_names(),
            vec![
                "DISCOVERY",
                "ENGAGEMENT",
                "MOST RECENT POSTS",
                "TOP POSTS",
                "FOLLOWERS",
                "AUDIENCE DEMOGRAPHICS",
                "CONTENT DEMOGRAPHICS"
            ]
        );
    }

    #[test]
    fn resolves_shared_and_inline_strings_numbers_and_gaps() {
        let mut wb = fixture();
        let rows = wb.sheet("discovery").unwrap().expect("found without case");
        assert_eq!(rows[0][0].as_deref(), Some("Overall Performance"), "an inline string");
        assert_eq!(rows[0][1].as_deref(), Some("1/1/2027 - 1/14/2027"));
        assert_eq!(rows[1][1].as_deref(), Some("12345"), "a number is its stored text");
        let rows = wb.sheet("TOP POSTS").unwrap().unwrap();
        assert!(rows[1].is_empty(), "a row left out of the file keeps its place");
        let header = &rows[2];
        assert_eq!(header[0].as_deref(), Some("Post URL"));
        assert_eq!(header[3], None, "the empty column between the two tables");
        assert_eq!(header[4].as_deref(), Some("Post URL"));
        assert!(wb.sheet("NO SUCH SHEET").unwrap().is_none());
    }

    #[test]
    fn decodes_entities_in_strings() {
        assert_eq!(
            shared_strings(&b"<sst><si><t>Q&amp;A &#x2014; &lt;live&gt;</t></si><si><r><t>a</t></r><r><t>b</t></r></si></sst>"[..])
                .unwrap(),
            vec!["Q&A \u{2014} <live>", "ab"]
        );
    }

    #[test]
    fn column_letters() {
        assert_eq!(column("A1"), Some(0));
        assert_eq!(column("Z9"), Some(25));
        assert_eq!(column("AA3"), Some(26));
        assert_eq!(column("12"), None);
    }

    #[test]
    fn a_file_that_is_not_a_workbook_is_refused() {
        let e = Workbook::from_reader(std::io::Cursor::new(b"not a zip".to_vec())).err().unwrap();
        assert!(e.contains("not an XLSX"), "{e}");
    }
}
