//! Small synthetic workbooks, written part by part.
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, ZipWriter};

pub fn archive(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Cell styles in both formats: 0 general, 1 date, 2 date and time, 3 time,
/// 4 duration.
const FORMATS: [u16; 5] = [0, 14, 22, 21, 46];

/// Sheets as (name, content of sheetData), and the shared strings.
pub fn xlsx(sheets: &[(&str, &str)], shared: &[&str]) -> Vec<u8> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    let (mut list, mut relations, mut bodies) = (String::new(), String::new(), Vec::new());
    for (index, (name, data)) in sheets.iter().enumerate() {
        let n = index + 1;
        list += &format!(r#"<sheet name="{name}" sheetId="{n}" r:id="rId{n}"/>"#);
        relations += &format!(
            r#"<Relationship Id="rId{n}" Type="{OFFICE}/worksheet" Target="worksheets/sheet{n}.xml"/>"#
        );
        bodies.push((
            format!("xl/worksheets/sheet{n}.xml"),
            format!(r#"<worksheet xmlns="{MAIN}"><sheetData>{data}</sheetData></worksheet>"#),
        ));
    }
    let formats: String = FORMATS
        .iter()
        .map(|id| format!(r#"<xf numFmtId="{id}"/>"#))
        .collect();
    let strings: String = shared
        .iter()
        .map(|text| format!("<si><t>{text}</t></si>"))
        .collect();
    let mut parts = vec![
        (
            "_rels/.rels".to_owned(),
            format!(
                r#"<Relationships xmlns="{PACKAGE}"><Relationship Id="rId1" Type="{OFFICE}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml".to_owned(),
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:r="{OFFICE}"><sheets>{list}</sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels".to_owned(),
            format!(r#"<Relationships xmlns="{PACKAGE}">{relations}</Relationships>"#),
        ),
        (
            "xl/styles.xml".to_owned(),
            format!(r#"<styleSheet xmlns="{MAIN}"><cellXfs>{formats}</cellXfs></styleSheet>"#),
        ),
        (
            "xl/sharedStrings.xml".to_owned(),
            format!(r#"<sst xmlns="{MAIN}">{strings}</sst>"#),
        ),
    ];
    parts.append(&mut bodies);
    let parts: Vec<_> = parts
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_bytes()))
        .collect();
    archive(&parts)
}

/// Rows of text cells from A1.
pub fn rows(rows: &[&[&str]]) -> String {
    let cell = |text: &&str| format!(r#"<c t="inlineStr"><is><t>{text}</t></is></c>"#);
    rows.iter()
        .map(|row| format!("<row>{}</row>", row.iter().map(cell).collect::<String>()))
        .collect()
}

/// One record of the old binary format.
pub fn record(kind: u16, content: &[u8]) -> Vec<u8> {
    let mut all = kind.to_le_bytes().to_vec();
    all.extend(u16::try_from(content.len()).unwrap().to_le_bytes());
    all.extend(content);
    all
}

/// The start of every cell record.
pub fn at(row: u16, column: u16, style: u16) -> Vec<u8> {
    [row, column, style]
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

pub fn number(row: u16, column: u16, style: u16, value: f64) -> Vec<u8> {
    record(
        0x0203,
        &[at(row, column, style), value.to_le_bytes().to_vec()].concat(),
    )
}

/// A cell that uses the shared string with this index.
pub fn shared(row: u16, column: u16, index: u32) -> Vec<u8> {
    record(
        0x00FD,
        &[at(row, column, 0), index.to_le_bytes().to_vec()].concat(),
    )
}

/// Sheets as (name, cell records), and the shared strings.
pub fn xls(sheets: &[(&str, Vec<u8>)], shared: &[&str]) -> Vec<u8> {
    let begin = |kind: u8| record(0x0809, &[&[0, 6, kind, 0][..], &[0; 12]].concat());
    let end = record(0x000A, &[]);
    let globals = |starts: &[u32]| {
        let mut all = begin(5);
        for format in FORMATS {
            let mut style = vec![0; 20];
            style[2..4].copy_from_slice(&format.to_le_bytes());
            all.extend(record(0x00E0, &style));
        }
        for ((name, _), start) in sheets.iter().zip(starts) {
            let mut content = start.to_le_bytes().to_vec();
            content.extend([0, 0, u8::try_from(name.len()).unwrap(), 0]);
            content.extend(name.as_bytes());
            all.extend(record(0x0085, &content));
        }
        let count = u32::try_from(shared.len()).unwrap().to_le_bytes();
        let mut strings = [count, count].concat();
        for text in shared {
            let units: Vec<u16> = text.encode_utf16().collect();
            strings.extend(u16::try_from(units.len()).unwrap().to_le_bytes());
            strings.push(1);
            strings.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        }
        // A string that does not fit goes on in the next record, after a flag.
        let first = strings.len().min(8001);
        all.extend(record(0x00FC, &strings[..first]));
        for part in strings[first..].chunks(8000) {
            all.extend(record(0x003C, &[&[1][..], part].concat()));
        }
        all.extend(&end);
        all
    };
    let mut start = globals(&vec![0; sheets.len()]).len();
    let mut starts = Vec::new();
    let mut bodies = Vec::new();
    for (_, cells) in sheets {
        starts.push(u32::try_from(start).unwrap());
        let body = [begin(0x10), cells.clone(), end.clone()].concat();
        start += body.len();
        bodies.extend(body);
    }
    compound("Workbook", &[globals(&starts), bodies].concat())
}

pub fn compound(name: &str, stream: &[u8]) -> Vec<u8> {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    let mut part = file.create_stream(name).unwrap();
    part.write_all(stream).unwrap();
    part.flush().unwrap();
    drop(part);
    file.into_inner().into_inner()
}
