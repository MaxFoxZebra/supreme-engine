//! Spreadsheets, as far as a job search needs them: every cell of an .xlsx,
//! .csv or .tsv as text, and one plain table written as a workbook.
//!
//! An .xlsx is a zip of XML parts, and the few parts a table needs are short to
//! read and to write.

use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use roxmltree::{Document, Node};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::provenance::newlines;
use crate::tracker::Error;
use crate::{paths, py};

pub const MAX_ROWS: usize = 5000;
/// As many as a sheet can have.
const MAX_COLS: usize = 16384;
const MAX_PART: u64 = 32 * 1024 * 1024;
/// The longest cell Python's csv takes.
const MAX_FIELD: usize = 131_072;

const M: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PR: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: String,
    /// What it is linked to, if anything.
    pub link: String,
}

pub type Row = Vec<Cell>;

pub struct Sheet {
    pub name: String,
    pub rows: Vec<Row>,
}

fn unsure<E: std::fmt::Display>(e: E) -> Error {
    Error::Unsure(e.to_string())
}

/// Every sheet of a file. `fits` counts the columns of a row that have names
/// we know, to tell what stands between the cells of a .csv.
pub fn read(path: &Path, fits: impl Fn(&[Cell]) -> usize) -> Result<Vec<Sheet>, Error> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let ext = ext.to_lowercase();
    if ext == "xlsx" {
        return workbook(path);
    }
    let raw = fs::read(path)?;
    if raw.len() as u64 > MAX_PART {
        return Err(unsure("a file that large"));
    }
    let text = newlines(&decode(&raw));
    let between = if ext == "tsv" {
        '\t'
    } else {
        delimiter(&text, fits)?
    };
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    Ok(vec![Sheet {
        name: name.into(),
        rows: split(&text, between, MAX_ROWS)?,
    }])
}

// --- .csv ---------------------------------------------------------------------

/// What Windows-1252 has where Latin-1 has control characters.
const CP1252: [char; 32] = [
    '€', '\u{fffd}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{fffd}', 'Ž',
    '\u{fffd}', '\u{fffd}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{fffd}',
    'ž', 'Ÿ',
];

fn decode(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.strip_prefix('\u{feff}').unwrap_or(s).to_string(),
        Err(_) => raw
            .iter()
            .map(|b| match b {
                0x80..=0x9f => CP1252[usize::from(b - 0x80)],
                b => char::from(*b),
            })
            .collect(),
    }
}

/// Whichever makes the most columns with names we know, then the widest rows.
fn delimiter(text: &str, fits: impl Fn(&[Cell]) -> usize) -> Result<char, Error> {
    let mut best = (',', (0, 0));
    for d in [',', ';', '\t'] {
        let rows = split(text, d, 10)?;
        let known = rows.iter().map(|r| fits(r)).max().unwrap_or(0);
        let wide = rows.iter().map(Vec::len).max().unwrap_or(0);
        if (known, wide) > best.1 {
            best = (d, (known, wide));
        }
    }
    Ok(best.0)
}

/// Rows of cells, as Python's csv reads them: a quote opens a cell only at
/// its start, and two of them in it are one.
fn split(text: &str, between: char, most: usize) -> Result<Vec<Row>, Error> {
    enum At {
        Start,
        Plain,
        Quoted,
        /// After a quote in a quoted cell: its end, or the first of two.
        Quote,
    }
    let (mut rows, mut row, mut cell, mut at) = (vec![], Row::new(), String::new(), At::Start);
    let mut any = false; // something on this line
    let mut long = false;
    let mut end = |cell: &mut String| {
        long |= cell.len() > MAX_FIELD && cell.chars().count() > MAX_FIELD;
        Cell {
            text: std::mem::take(cell),
            link: String::new(),
        }
    };
    for c in text.chars() {
        if rows.len() == most {
            break;
        }
        match (&at, c) {
            (At::Quoted, '"') => at = At::Quote,
            (At::Quoted, c) => cell.push(c),
            (_, '\n') => {
                if any {
                    row.push(end(&mut cell));
                }
                rows.push(std::mem::take(&mut row));
                (at, any) = (At::Start, false);
                continue;
            }
            (_, c) if c == between => {
                row.push(end(&mut cell));
                at = At::Start;
            }
            (At::Start, '"') => at = At::Quoted,
            (At::Quote, '"') => {
                cell.push('"');
                at = At::Quoted;
            }
            (_, c) => {
                cell.push(c);
                at = At::Plain;
            }
        }
        any = true;
    }
    if any && rows.len() < most {
        row.push(end(&mut cell));
        rows.push(row);
    }
    if long {
        return Err(unsure("a cell that long"));
    }
    Ok(rows)
}

// --- .xlsx --------------------------------------------------------------------

type Parts = ZipArchive<fs::File>;

/// A part of the workbook as text; None when there is none, or nothing in it.
fn part(z: &mut Parts, name: &str) -> Result<Option<String>, Error> {
    let f = match z.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(unsure(e)),
    };
    if f.size() > MAX_PART {
        return Err(unsure(format!("{name} is too large to read")));
    }
    let mut raw = Vec::new();
    f.take(MAX_PART + 1).read_to_end(&mut raw)?;
    let text = String::from_utf8(raw).map_err(unsure)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    // Said to be something else than it reads as.
    let head = text.split("?>").next().unwrap_or("").to_lowercase();
    if head.starts_with("<?xml") && head.contains("encoding") && !head.contains("utf-8") {
        return Err(unsure("an encoding other than UTF-8"));
    }
    Ok(Some(text.to_string()).filter(|t| !t.is_empty()))
}

/// The relationships of a part, from id to target.
fn rels(z: &mut Parts, name: &str) -> Result<HashMap<String, String>, Error> {
    let Some(raw) = part(z, name)? else {
        return Ok(HashMap::new());
    };
    let doc = Document::parse(&raw).map_err(unsure)?;
    Ok(all(doc.root_element(), PR, "Relationship")
        .filter_map(|r| Some((r.attribute("Id")?.into(), r.attribute("Target")?.into())))
        .collect())
}

fn all<'a, 'i>(
    n: Node<'a, 'i>,
    ns: &'static str,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    n.descendants().filter(move |n| n.has_tag_name((ns, name)))
}

fn child<'a, 'i>(n: Node<'a, 'i>, name: &'static str) -> Option<Node<'a, 'i>> {
    n.children().find(|n| n.has_tag_name((M, name)))
}

/// What an element says before its first child element.
fn said(n: Node) -> String {
    n.children()
        .take_while(|c| !c.is_element())
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
        .collect()
}

/// The text in all the runs of an element.
fn runs(n: Node) -> String {
    all(n, M, "t").map(said).collect()
}

/// Which column a cell named so is in.
fn column(cell: &str) -> Result<usize, Error> {
    let mut n = 0;
    for b in cell.bytes().take_while(u8::is_ascii_uppercase) {
        n = n * 26 + usize::from(b - b'A') + 1;
        if n > MAX_COLS {
            break;
        }
    }
    match n {
        1..=MAX_COLS => Ok(n - 1),
        _ => Err(unsure(format!("{cell} is not a cell"))),
    }
}

fn workbook(path: &Path) -> Result<Vec<Sheet>, Error> {
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)HYPERLINK\(\s*"([^"]+)""#).expect("a pattern"));
    let mut z = ZipArchive::new(fs::File::open(path)?).map_err(unsure)?;
    let Some(book) = part(&mut z, "xl/workbook.xml")? else {
        return Ok(vec![]);
    };
    let book = Document::parse(&book).map_err(unsure)?;
    let targets = rels(&mut z, "xl/_rels/workbook.xml.rels")?;
    let shared: Vec<String> = match part(&mut z, "xl/sharedStrings.xml")? {
        Some(raw) => {
            let doc = Document::parse(&raw).map_err(unsure)?;
            all(doc.root_element(), M, "si").map(runs).collect()
        }
        None => vec![],
    };
    let mut out = Vec::new();
    for sheet in all(book.root_element(), M, "sheet") {
        let target = sheet.attribute((R, "id")).and_then(|id| targets.get(id));
        let target = target.map_or("", String::as_str);
        let name = if target.starts_with('/') {
            target.trim_start_matches('/').to_string()
        } else {
            format!("xl/{target}")
        };
        let Some(raw) = part(&mut z, &name)? else {
            continue;
        };
        let (base, file) = name
            .rsplit_once('/')
            .ok_or_else(|| unsure("a sheet kept at the top"))?;
        let links = rels(&mut z, &format!("{base}/_rels/{file}.rels"))?;
        let doc = Document::parse(&raw).map_err(unsure)?;
        let root = doc.root_element();
        let mut linked: HashMap<&str, &str> = HashMap::new();
        for h in all(root, M, "hyperlink") {
            let to = h.attribute((R, "id")).and_then(|id| links.get(id));
            if let (Some(to), Some(cells)) = (to, h.attribute("ref")) {
                if !to.is_empty() && !cells.is_empty() {
                    linked.insert(cells.split(':').next().unwrap_or(""), to);
                }
            }
        }
        let mut rows = Vec::new();
        for r in all(root, M, "row").take(MAX_ROWS) {
            let mut cells = Row::new();
            for c in all(r, M, "c") {
                let at = c.attribute("r").unwrap_or("");
                let v = child(c, "v").map(said).unwrap_or_default();
                let digits = !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
                let text = match c.attribute("t") {
                    Some("s") if digits => {
                        let i: Option<usize> = v.parse().ok();
                        i.and_then(|i| shared.get(i)).cloned().unwrap_or_default()
                    }
                    Some("inlineStr") => child(c, "is").map(runs).unwrap_or_default(),
                    Some("b") => if v == "1" { "TRUE" } else { "FALSE" }.into(),
                    _ => v,
                };
                let mut link = linked.get(at).copied().unwrap_or("").to_string();
                if link.is_empty() {
                    let formula = child(c, "f").map(said).unwrap_or_default();
                    if let Some(m) = LINK.captures(&formula) {
                        link = m[1].into();
                    }
                }
                let i = if at.is_empty() {
                    cells.len()
                } else {
                    column(at)?
                };
                if cells.len() < i {
                    cells.resize(i, Cell::default());
                }
                cells.push(Cell { text, link });
            }
            rows.push(cells);
        }
        out.push(Sheet {
            name: sheet.attribute("name").unwrap_or("").into(),
            rows,
        });
    }
    Ok(out)
}

// --- writing ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Plain = 0,
    Header = 1,
    Link = 2,
    /// Long text, on as many lines as it takes.
    Wrapped = 3,
}

/// A column's name and how wide it is.
pub type Column<'a> = (&'a str, u32);

fn letters(mut i: usize) -> String {
    let mut s = Vec::new();
    i += 1;
    while i > 0 {
        s.push(b'A' + ((i - 1) % 26) as u8);
        i = (i - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).expect("letters")
}

/// XML 1.0 cannot carry most control characters; a cell holds 32767 at most.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !matches!(c, '\0'..='\x08' | '\x0b' | '\x0c' | '\x0e'..='\x1f' | '\u{fffe}' | '\u{ffff}')
        })
        .take(32000)
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn cell(at: &str, value: &str, look: Look) -> String {
    let s = match look {
        Look::Plain => String::new(),
        look => format!(r#" s="{}""#, look as u8),
    };
    if value.is_empty() {
        return format!(r#"<c r="{at}"{s}/>"#);
    }
    let value = clean(value);
    format!(r#"<c r="{at}"{s} t="inlineStr"><is><t xml:space="preserve">{value}</t></is></c>"#)
}

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

/// Write a table as a workbook of one sheet: a bold header row that stays
/// put, a filter on every column, and each link clickable. The file as it was
/// stays until the new one is whole.
pub fn write(
    path: &Path,
    name: &str,
    columns: &[Column],
    rows: &[Vec<(&str, Look)>],
) -> Result<(), Error> {
    let mut body = String::from(r#"<row r="1">"#);
    for (i, (c, _)) in columns.iter().enumerate() {
        body += &cell(&format!("{}1", letters(i)), c, Look::Header);
    }
    body += "</row>";
    let (mut hyper, mut targets) = (String::new(), String::new());
    let mut links = 0;
    for (n, row) in (2..).zip(rows) {
        body += &format!(r#"<row r="{n}">"#);
        for (i, (value, look)) in row.iter().enumerate() {
            let at = format!("{}{n}", letters(i));
            body += &cell(&at, value, *look);
            if *look == Look::Link {
                links += 1;
                hyper += &format!(r#"<hyperlink ref="{at}" r:id="rId{links}"/>"#);
                let to = clean(value).replace('"', "&quot;");
                targets += &format!(
                    r#"<Relationship Id="rId{links}" Type="{R}/hyperlink" Target="{to}" TargetMode="External"/>"#
                );
            }
        }
        body += "</row>";
    }
    let (right, bottom) = (letters(columns.len() - 1), rows.len() + 1);
    let widths: String = (1..)
        .zip(columns)
        .map(|(i, (_, w))| format!(r#"<col min="{i}" max="{i}" width="{w}" customWidth="1"/>"#))
        .collect();
    if links > 0 {
        hyper = format!("<hyperlinks>{hyper}</hyperlinks>");
    }
    let related =
        |body: &str| format!(r#"{XML}<Relationships xmlns="{PR}">{body}</Relationships>"#);
    let mut parts = vec![
        ("[Content_Types].xml", format!("{XML}{CONTENT_TYPES}")),
        (
            "_rels/.rels",
            related(&format!(
                r#"<Relationship Id="rId1" Type="{R}/officeDocument" Target="xl/workbook.xml"/>"#
            )),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"{XML}<workbook xmlns="{M}" xmlns:r="{R}"><sheets><sheet name="{name}" sheetId="1" r:id="rId1"/></sheets><definedNames><definedName name="_xlnm._FilterDatabase" localSheetId="0" hidden="1">'{name}'!$A$1:${right}${bottom}</definedName></definedNames></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            related(&format!(
                r#"<Relationship Id="rId1" Type="{R}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{R}/styles" Target="styles.xml"/>"#
            )),
        ),
        (
            "xl/styles.xml",
            format!(r#"{XML}<styleSheet xmlns="{M}">{STYLES}</styleSheet>"#),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                r#"{XML}<worksheet xmlns="{M}" xmlns:r="{R}"><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols>{widths}</cols><sheetData>{body}</sheetData><autoFilter ref="A1:{right}{bottom}"/>{hyper}</worksheet>"#
            ),
        ),
    ];
    if links > 0 {
        parts.push(("xl/worksheets/_rels/sheet1.xml.rels", related(&targets)));
    }
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let how = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, text) in parts {
        z.start_file(name, how).map_err(unsure)?;
        z.write_all(text.as_bytes())?;
    }
    let data = z.finish().map_err(unsure)?.into_inner();
    Ok(paths::write_if_free(path, data)?)
}

const CONTENT_TYPES: &str = concat!(
    r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
    r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
    r#"<Default Extension="xml" ContentType="application/xml"/>"#,
    r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#,
    r#"<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
    r#"<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>"#,
    r#"</Types>"#
);

/// The looks a cell can have, in the order of [`Look`].
const STYLES: &str = concat!(
    r#"<fonts count="3"><font><sz val="11"/><name val="Calibri"/></font>"#,
    r#"<font><b/><sz val="11"/><name val="Calibri"/></font>"#,
    r#"<font><u/><sz val="11"/><color rgb="FF0563C1"/><name val="Calibri"/></font></fonts>"#,
    r#"<fills count="2"><fill><patternFill patternType="none"/></fill>"#,
    r#"<fill><patternFill patternType="gray125"/></fill></fills>"#,
    r#"<borders count="1"><border/></borders>"#,
    r#"<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>"#,
    r#"<cellXfs count="4"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>"#,
    r#"<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>"#,
    r#"<xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1"/>"#,
    r#"<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1">"#,
    r#"<alignment wrapText="1" vertical="top"/></xf></cellXfs>"#,
    r#"<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>"#
);

/// The first web address in a text.
pub fn url(s: &str) -> Option<&str> {
    let ends = |c: char| py::is_space(c) || matches!(c, '"' | '\'' | '<' | '>');
    s.match_indices("http").find_map(|(i, _)| {
        let rest = &s[i + 4..];
        let after = rest.strip_prefix("://").or(rest.strip_prefix("s://"))?;
        let n = after.find(ends).unwrap_or(after.len());
        (n > 0).then(|| &s[i..s.len() - after.len() + n])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, d: char) -> Vec<Vec<String>> {
        let rows = split(text, d, 100).unwrap();
        let texts = |r: Row| r.into_iter().map(|c| c.text).collect();
        rows.into_iter().map(texts).collect()
    }

    #[test]
    fn cells_and_lines() {
        assert_eq!(rows("a,b\n\nc", ','), [vec!["a", "b"], vec![], vec!["c"]]);
        assert_eq!(
            rows("\"a,\"\"b\"\"\nc\",d,\n", ','),
            [["a,\"b\"\nc", "d", ""]]
        );
        assert_eq!(rows("a \"b\",\"c\"d\"\n", ','), [["a \"b\"", "cd\""]]);
        assert!(rows("", ',').is_empty());
        assert_eq!(split("a\nb\nc", ',', 2).unwrap().len(), 2);
        assert_eq!(decode(b"\x80 \xe9\x81"), "€ é\u{fffd}");
    }

    #[test]
    fn columns_by_letter() {
        for (i, s) in [(0, "A"), (25, "Z"), (26, "AA"), (701, "ZZ"), (702, "AAA")] {
            assert_eq!(letters(i), s);
            assert_eq!(column(&format!("{s}12")).unwrap(), i);
        }
        for odd in ["12", "a1", "XFE1", "ZZZZZZZZZZZZZZZZZZ1"] {
            assert!(column(odd).is_err(), "{odd}");
        }
    }

    #[test]
    fn addresses() {
        assert_eq!(url("see https://a.b/c d"), Some("https://a.b/c"));
        assert_eq!(url("http:// http https://é\""), Some("https://é"));
        assert_eq!(url("ftp://a"), None);
    }
}
