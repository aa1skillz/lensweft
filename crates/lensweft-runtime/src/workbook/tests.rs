use super::*;
use calamine::{DataRef, Reader as _};
use lensweft_wait::WaitError;

#[path = "../../tests/support/old_workbook.rs"]
mod old_sample;
#[path = "../../tests/support/workbook.rs"]
mod sample;
use old_sample::*;
use sample::*;

fn read(bytes: &[u8], name: &str, range: &str) -> Result<DataTable, ReadError> {
    let area = (!range.is_empty()).then(|| Area::parse(range).unwrap());
    sheet(bytes, name, area, &|| Ok(()))
}

fn shown(table: &DataTable) -> Vec<Vec<&str>> {
    let mut all = vec![table.columns.iter().map(String::as_str).collect()];
    all.extend(
        table
            .rows
            .iter()
            .map(|row| row.cells.iter().map(String::as_str).collect()),
    );
    all
}

fn refused(bytes: &[u8], name: &str, range: &str) -> ReadError {
    read(bytes, name, range).unwrap_err()
}

fn over_limit(what: Quantity, found: u64, limit: usize) -> ReadError {
    what.within(found, limit).unwrap_err().into()
}

#[test]
fn a_range_is_cells_or_whole_columns_and_nothing_else() {
    let area = |columns, rows| Some(Area { columns, rows });
    for (text, expected) in [
        ("A1:C10", area((0, 2), Some((0, 9)))),
        ("$b$2:$d$40", area((1, 3), Some((1, 39)))),
        ("C10:A1", area((0, 2), Some((0, 9)))),
        ("B2", area((1, 1), Some((1, 1)))),
        ("A:C", area((0, 2), None)),
        (
            "XFD1048576",
            area((16_383, 16_383), Some((1_048_575, 1_048_575))),
        ),
        ("XFE1", None),
        ("A1048577", None),
        ("A0", None),
        ("A01", None),
        ("A", None),
        ("A:C5", None),
        ("1:5", None),
        ("", None),
        (" A1", None),
        ("A1:B2:C3", None),
        ("Sheet1!A1:B2", None),
        ("Orders", None),
        ("A1,B2", None),
        ("$$A1", None),
        ("A$", None),
        ("A$:B$", None),
        ("Á1", None),
    ] {
        assert_eq!(Area::parse(text), expected, "{text:?}");
    }
}

#[test]
fn both_formats_give_the_same_values_as_text() {
    let xlsx = xlsx(
        &[(
            "Đơn hàng",
            r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
            <row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>0.30000000000000004</v></c></row>
            <row r="3"><c r="A3" t="b"><v>1</v></c><c r="B3" s="1"><v>46014</v></c></row>
            <row r="4"><c r="A4" t="e"><v>#DIV/0!</v></c><c r="B4" s="2"><v>46014.5</v></c></row>
            <row r="5"><c r="B5" s="3"><v>0.25</v></c></row>
            <row r="6"><c r="A6"><f>1+1</f><v>2</v></c><c r="B6" s="4"><v>1.5</v></c></row>
            <row r="7"><c r="A7" t="str"><f>""</f><v></v></c></row>"#,
        )],
        &["Tên", "Giá trị", "Trà &amp; bánh"],
    );
    let cells = [
        shared(0, 0, 0),
        shared(0, 1, 1),
        shared(1, 0, 2),
        number(1, 1, 0, 0.1 + 0.2),
        record(0x0205, &[at(2, 0, 0), vec![1, 0]].concat()),
        number(2, 1, 1, 46014.0),
        record(0x0205, &[at(3, 0, 0), vec![7, 1]].concat()),
        number(3, 1, 2, 46014.5),
        number(4, 1, 3, 0.25),
        // A formula with its saved value and one token.
        record(
            0x0006,
            &[
                at(5, 0, 0),
                2f64.to_le_bytes().to_vec(),
                vec![0; 6],
                vec![3, 0, 0x1E, 2, 0],
            ]
            .concat(),
        ),
        number(5, 1, 4, 1.5),
    ]
    .concat();
    let xls = xls(&[("Orders", cells)], &["Tên", "Giá trị", "Trà & bánh"]);
    for (bytes, name) in [(xlsx, "Đơn hàng"), (xls, "Orders")] {
        let table = read(&bytes, name, "").unwrap();
        assert_eq!(
            shown(&table),
            [
                ["Tên", "Giá trị"],
                ["Trà & bánh", "0.3"],
                ["TRUE", "2025-12-23"],
                ["#DIV/0!", "2025-12-23 12:00:00"],
                ["", "06:00:00"],
                ["2", "36:00:00"],
            ]
        );
        assert_eq!(table.rows[0].line, 2);
        assert_eq!(table.kinds, [Scalar::Text; 2]);
    }
}

#[test]
fn numbers_keep_the_digits_excel_keeps() {
    for (number, expected) in [
        (0.1 + 0.2, "0.3"),
        (-0.0, "0"),
        (1234567890.0, "1234567890"),
        (-12.5, "-12.5"),
        (1e21, "1000000000000000000000"),
        (0.000001, "0.000001"),
        (f64::NAN, "#NUM!"),
        (f64::INFINITY, "#NUM!"),
    ] {
        assert_eq!(decimal(number), expected);
    }
}

#[test]
fn a_range_selects_the_table_and_its_first_row_is_the_header() {
    let data = r#"<row r="2"><c r="B2" t="inlineStr"><is><t>Title</t></is></c></row>
        <row r="4"><c r="B4" t="inlineStr"><is><t>Item</t></is></c>
            <c r="C4" t="inlineStr"><is><t>Count</t></is></c></row>
        <row r="5"><c r="B5" t="inlineStr"><is><t>Tea</t></is></c><c r="C5"><v>2</v></c></row>
        <row r="7"><c r="C7"><v>9</v></c></row>"#;
    let book = xlsx(&[("Data", data)], &[]);
    let expected = [["Item", "Count"], ["Tea", "2"], ["", ""], ["", "9"]];
    assert_eq!(shown(&read(&book, "Data", "B4:C99").unwrap()), expected);
    assert_eq!(shown(&read(&book, "Data", "$C$7:$B$4").unwrap()), expected);
    assert_eq!(read(&book, "Data", "B4:C5").unwrap().rows.len(), 1);
    // Row 2 has one name for two columns; row 3 is blank; D has no name.
    for range in ["", "B:C", "B3:C7", "B4:D7", "F1:G9"] {
        assert_eq!(refused(&book, "Data", range), ReadError::InvalidHeader);
    }
    assert_eq!(shown(&read(&book, "Data", "B4:C4").unwrap()).len(), 1);
    let twice = xlsx(&[("Data", &rows(&[&["A", "A"], &["1", "2"]]))], &[]);
    assert_eq!(refused(&twice, "Data", ""), ReadError::InvalidHeader);
}

#[test]
fn the_sheet_name_is_exact() {
    let book = xlsx(&[("Data", &rows(&[&["A"]])), ("Empty", "")], &[]);
    assert_eq!(refused(&book, "data", ""), ReadError::MissingSheet);
    assert_eq!(refused(&book, "Empty", ""), ReadError::InvalidHeader);
    let book = xls(&[("Data", number(0, 0, 0, 1.0)), ("Empty", vec![])], &[]);
    assert_eq!(shown(&read(&book, "Data", "").unwrap()), [["1"]]);
    assert_eq!(refused(&book, "data", ""), ReadError::MissingSheet);
    assert_eq!(refused(&book, "Empty", ""), ReadError::InvalidHeader);
}

#[test]
fn the_sheets_of_a_file_are_listed_in_their_order() {
    let names = |bytes: &[u8]| {
        let sheets = sheet_names(bytes, &|| Ok(())).unwrap();
        let shown = sheets.into_iter().filter(|sheet| !sheet.hidden);
        shown.map(|sheet| sheet.name).collect::<Vec<_>>()
    };
    let cells = rows(&[&["A"]]);
    let book = xlsx(
        &[("Tháng 12", &cells), ("Empty", ""), ("Data", &cells)],
        &[],
    );
    assert_eq!(names(&book), ["Tháng 12", "Empty", "Data"]);
    for name in names(&book) {
        assert_ne!(read(&book, &name, "").err(), Some(ReadError::MissingSheet));
    }
    let book = xls(&[("Data", number(0, 0, 0, 1.0)), ("Empty", vec![])], &[]);
    assert_eq!(names(&book), ["Data", "Empty"]);
    // Of two with one name, a step finds the last.
    let one = || number(0, 0, 0, 1.0);
    let book = xls(&[("Data", one()), ("B", one()), ("Data", one())], &[]);
    assert_eq!(names(&book), ["B", "Data"]);
    assert_eq!(
        sheet_names(b"no workbook", &|| Ok(())),
        Err(ReadError::InvalidWorkbook)
    );
    let stopped = ReadError::Wait(WaitError::Cancelled);
    assert_eq!(sheet_names(&book, &|| Err(stopped)), Err(stopped));
}

#[test]
fn a_sheet_over_the_limits_is_refused_but_a_smaller_range_is_read() {
    // 1,000 columns. Blank cells up to the last value count as cells.
    let wide = |rows: usize| {
        let mut all = String::from("<row>");
        for column in 0..1000 {
            all += &format!(r#"<c t="inlineStr"><is><t>c{column}</t></is></c>"#);
        }
        all + &format!(r#"</row><row r="{rows}"><c><v>1</v></c></row>"#)
    };
    for rows in [1999, 2000] {
        let full = xlsx(&[("Data", &wide(rows))], &[]);
        assert_eq!(read(&full, "Data", "").unwrap().rows.len(), rows - 1);
    }
    let over = xlsx(&[("Data", &wide(2001))], &[]);
    let cells = |found| over_limit(Quantity::TableCells, found, MAX_TABLE_CELLS);
    assert_eq!(refused(&over, "Data", ""), cells(2_001_000));
    assert_eq!(read(&over, "Data", "A1:B2001").unwrap().rows.len(), 2000);
    // Two cells at opposite corners describe a sheet of 17 billion cells.
    let corners = r#"<row r="1"><c r="A1"><v>1</v></c></row>
        <row r="1048576"><c r="XFD1048576"><v>1</v></c></row>"#;
    let sparse = xlsx(&[("Data", corners)], &[]);
    assert_eq!(refused(&sparse, "Data", ""), cells(1_048_576 * 16_384));
    assert_eq!(shown(&read(&sparse, "Data", "A1").unwrap()), [["1"]]);
    let text = "x".repeat(MAX_TABLE_TEXT);
    let long = xlsx(&[("Data", &rows(&[&[&text]]))], &[]);
    assert!(read(&long, "Data", "").is_ok());
    let long = xlsx(&[("Data", &rows(&[&[&text], &["y"]]))], &[]);
    let found = MAX_TABLE_TEXT as u64 + 1;
    assert_eq!(
        refused(&long, "Data", ""),
        over_limit(Quantity::TableText, found, MAX_TABLE_TEXT)
    );
    assert_eq!(
        refused(&vec![b'P'; MAX_TABLE_FILE_BYTES + 1], "Data", ""),
        over_limit(Quantity::FileBytes, found, MAX_TABLE_FILE_BYTES)
    );
}

#[test]
fn an_archive_that_unpacks_into_too_much_is_refused() {
    let zeros = vec![b' '; MAX_UNPACKED + 1];
    let bomb = archive(&[("xl/media/image.bin", &zeros)]);
    assert!(bomb.len() < 64 * 1024);
    assert_eq!(refused(&bomb, "Data", ""), ReadError::TooLarge);
    let bomb = archive(&[("XL/Styles.xml", &zeros[..=MAX_STYLES])]);
    assert_eq!(refused(&bomb, "Data", ""), ReadError::TooLarge);
    let names: Vec<_> = (0..=MAX_PARTS).map(|n| n.to_string()).collect();
    let parts: Vec<_> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
    assert_eq!(refused(&archive(&parts), "Data", ""), ReadError::TooLarge);
}

/// The archive check alone, on parts with these names and sizes.
fn unpacks(parts: &[(&str, &[u8])]) -> Result<(), ReadError> {
    let refused = Cell::new(None);
    let archive = archive(parts);
    unpacks_within_limits(Checked {
        bytes: Cursor::new(&archive[..]),
        check: &|| Ok(()),
        refused: &refused,
    })
}

#[test]
fn only_sheets_and_shared_strings_may_unpack_into_more() {
    let large = vec![b' '; MAX_UNPACKED + 1];
    for (name, expected) in [
        ("xl/worksheets/sheet1.xml", Ok(())),
        ("XL\\Worksheets\\Sheet1.xml", Ok(())),
        ("xl/sharedStrings.xml", Ok(())),
        ("xl/workbook.xml", Err(ReadError::TooLarge)),
        ("xl/worksheets/styles.xml", Err(ReadError::TooLarge)),
        ("sheet1.xml", Err(ReadError::TooLarge)),
    ] {
        assert_eq!(unpacks(&[(name, &large)]), expected, "{name}");
    }
    // calamine takes the part that the package names for the workbook and
    // keeps it in memory, whatever it is called.
    let sheet = "xl/worksheets/sheet1.xml";
    let wide: Vec<u8> = "xl/worksheets/a".bytes().flat_map(|b| [b, 0]).collect();
    for (named, expected) in [
        (&b"xl/workbook.xml"[..], Ok(())),
        (b"xl/worksheets/sheet1.xml", Err(ReadError::TooLarge)),
        (b"XL\\WORKSHEETS\\sheet1.xml", Err(ReadError::TooLarge)),
        (b"xl/sharedStrings.xml", Err(ReadError::TooLarge)),
        (b"xl/work&#115;heets/sheet1.xml", Err(ReadError::TooLarge)),
        (&wide, Err(ReadError::TooLarge)),
    ] {
        for rels in ["_rels/.rels", "_RELS\\.rels"] {
            assert_eq!(unpacks(&[(sheet, &large), (rels, named)]), expected);
        }
    }
}

#[test]
fn sheets_that_unpack_into_too_much_together_are_refused() {
    let half = vec![b' '; MAX_UNPACKED_CELLS / 2];
    let parts = |last: &'static [u8]| {
        unpacks(&[
            ("xl/worksheets/sheet1.xml", &half),
            ("xl/worksheets/sheet2.xml", &half),
            ("xl/sharedStrings.xml", last),
        ])
    };
    assert_eq!(parts(b""), Ok(()));
    assert_eq!(parts(b" "), Err(ReadError::TooLarge));
}

/// Wherever the text begins and whatever is around it. Escapes count as they are
/// written.
#[test]
fn the_length_of_a_long_text_is_that_of_its_letters() {
    let long = "y".repeat(MAX_TABLE_TEXT - 10);
    let cut = MAX_TABLE_TEXT / 2;
    let (left, right) = long.split_at(cut);
    let space = " ".repeat(40);
    for (name, text, length) in [
        ("plain", format!("<si><t>{long}</t></si>"), 0),
        (
            "sign in a name",
            format!("<si><t a=\">>\" b='<'>{long}</t></si>"),
            0,
        ),
        (
            "comments",
            format!("<!--><si><t>--><!-- > <t> --><si><t>{left}<!-- </t> -->{right}</t></si>"),
            0,
        ),
        (
            "quoted",
            format!("<si><t>{left}<![CDATA[</t>]]>{right}</t></si>"),
            4,
        ),
        (
            "space",
            format!("<si><t>{space}\n{left}{space}{right}&#32;\t</t></si>"),
            40,
        ),
        (
            "kept space",
            format!("<si><t xml:space=\"preserve\"> {long}\r\n</t></si>"),
            2,
        ),
        (
            "entities",
            format!("<si><t>&amp;{long}&#x1EBF;&#128039;</t></si>"),
            8,
        ),
        (
            "escapes",
            format!("<si><t>_x0041_{long}_xD83D__xDCF7__x1EBF__x00G1_</t></si>"),
            35,
        ),
        (
            "phonetic",
            format!("<si><t>{long}</t><rPh><t>{long}{long}</t></rPh></si>"),
            0,
        ),
        ("other prefix", format!("<p:si><p:t>{long}</p:t></p:si>"), 0),
    ] {
        let count = |more: usize| {
            let text = text.replacen("yy", &"y".repeat(2 + more), 1);
            strings_of(&format!("<sst>{text}</sst>")).map(|_| ())
        };
        let real = MAX_TABLE_TEXT - 10 + length;
        let room = MAX_TABLE_TEXT.saturating_sub(real);
        if real <= MAX_TABLE_TEXT {
            assert_eq!(count(room), Ok(()), "{name}");
        }
        let found = real.max(MAX_TABLE_TEXT + 1);
        assert_eq!(
            count(found - real),
            Err(over_limit(
                Quantity::TableText,
                found as u64,
                MAX_TABLE_TEXT
            )),
            "{name}"
        );
    }
}

#[test]
fn an_old_workbook_cannot_describe_more_than_is_read() {
    // Two far cells, on the sheet that is read or on another one.
    let far = [number(0, 0, 0, 1.0), number(65_535, 255, 0, 1.0)].concat();
    let book = xls(&[("Data", number(0, 0, 0, 1.0)), ("Far", far)], &[]);
    assert_eq!(shown(&read(&book, "Data", "").unwrap()), [["1"]]);
    assert_eq!(
        refused(&book, "Far", ""),
        over_limit(Quantity::TableCells, 65_536 * 256, MAX_TABLE_CELLS)
    );
    assert_eq!(shown(&read(&book, "Far", "A1:A1").unwrap()), [["1"]]);
    // One long shared string that many cells use, continued over records.
    let long = "é".repeat(30_000);
    let uses = |count: u16| (0..count).flat_map(|row| shared(row, 0, 0)).collect();
    let book = xls(&[("Data", uses(1200))], &[&long]);
    assert_eq!(
        refused(&book, "Data", ""),
        over_limit(Quantity::TableText, 1200 * 60_000, MAX_TABLE_TEXT)
    );
    let book = xls(
        &[
            ("Data", [shared(0, 0, 1), shared(1, 0, 2)].concat()),
            ("Long", uses(2)),
        ],
        &[&long, "Name", "Value"],
    );
    assert_eq!(
        shown(&read(&book, "Data", "").unwrap()),
        [["Name"], ["Value"]]
    );
}

#[test]
fn a_sheet_that_does_not_start_at_its_own_beginning_is_refused() {
    let book = |starts: [u32; 2]| {
        let mut stream = record(0x0809, &[0, 6, 5, 0]);
        for (name, start) in b"AB".iter().zip(starts) {
            let mut content = start.to_le_bytes().to_vec();
            content.extend([0, 0, 1, 0, *name]);
            stream.extend(record(0x0085, &content));
        }
        stream.extend(record(0x000A, &[]));
        assert_eq!(stream.len(), 38);
        for value in [1.0, 2.0] {
            stream.extend(record(0x0809, &[0, 6, 0x10, 0]));
            stream.extend(number(0, 0, 0, value));
            stream.extend(record(0x000A, &[]));
        }
        compound("Workbook", &stream)
    };
    let good = book([38, 68]);
    assert_eq!(shown(&read(&good, "B", "").unwrap()), [["2"]]);
    for starts in [[38, 38], [38, 46], [38, 9_999]] {
        assert_eq!(refused(&book(starts), "A", ""), ReadError::InvalidWorkbook);
    }
}

/// Globals that name each sheet and where it begins, then `body`.
fn old_stream(names: &[(&str, usize)], strings: &[u8], body: &[u8]) -> Vec<u8> {
    let globals = |first: usize| {
        let mut all = record(0x0809, &[0, 6, 5, 0]);
        for (name, start) in names {
            let start = u32::try_from(first + start).unwrap().to_le_bytes();
            let length = [0, 0, u8::try_from(name.len()).unwrap(), 0];
            all.extend(record(0x0085, &[&start, &length, name.as_bytes()].concat()));
        }
        [&all[..], strings, &record(0x000A, &[])].concat()
    };
    let first = globals(0).len();
    compound("Workbook", &[&globals(first), body].concat())
}

#[test]
fn a_sheet_ends_at_its_own_end_whatever_is_inside() {
    let begin = record(0x0809, &[0, 6, 0x10, 0]);
    let end = record(0x000A, &[]);
    // An embedded chart, with a chart of its own, has records of cells too.
    let inner = [&begin[..], &number(7, 7, 0, 9.0), &end].concat();
    let chart = [&begin[..], &inner, &number(8, 8, 0, 9.0), &end].concat();
    let sheet = |value| {
        [
            begin.clone(),
            number(0, 0, 0, value),
            chart.clone(),
            number(1, 0, 0, value),
            end.clone(),
        ]
        .concat()
    };
    let (one, two) = (sheet(1.0), sheet(2.0));
    let names = [("One", 0), ("Two", one.len())];
    let good = old_stream(&names, &[], &[&one[..], &two].concat());
    assert_eq!(shown(&read(&good, "One", "").unwrap()), [["1"], ["1"]]);
    assert_eq!(shown(&read(&good, "Two", "").unwrap()), [["2"], ["2"]]);
    // The last end may be missing, but not half of a record.
    let open = &two[..two.len() - end.len()];
    let missing = old_stream(&names, &[], &[&one[..], open].concat());
    assert_eq!(shown(&read(&missing, "Two", "").unwrap()), [["2"], ["2"]]);
    let cut = old_stream(&names, &[], &[&one[..], &open[..open.len() - 1]].concat());
    assert_eq!(refused(&cut, "Two", ""), ReadError::InvalidWorkbook);
}

/// Sheets that begin one after another and never end, sheets inside one
/// another, and a sheet that begins where the globals do.
#[test]
fn the_work_for_an_old_workbook_grows_only_with_its_size() {
    let begin = record(0x0809, &[]);
    let names: Vec<_> = (0..4000).map(|n| format!("S{n:04}")).collect();
    let sheets: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(n, name)| (name.as_str(), n * begin.len()))
        .collect();
    let nothing = record(0, &[]).repeat(1_000_000);
    let ends = record(0x000A, &[]).repeat(4000);
    for body in [
        [&begin.repeat(4000)[..], &nothing].concat(),
        [&begin.repeat(4000)[..], &nothing, &ends].concat(),
    ] {
        let book = old_stream(&sheets, &[], &body);
        for name in ["S0000", "S3999"] {
            let polls = Cell::new(0_usize);
            let count = || {
                polls.set(polls.get() + 1);
                Ok(())
            };
            assert_eq!(
                sheet(&book, name, None, &count).unwrap_err(),
                ReadError::InvalidHeader
            );
            // Every record is one check: each is visited a few times at most.
            assert!(polls.get() < 6_000_000, "{name}: {}", polls.get());
        }
    }
    let mut stream = record(0x0809, &[0, 6, 5, 0]);
    stream.extend(record(0x0085, &[0, 0, 0, 0, 0, 0, 1, 0, b'A']));
    let book = compound("Workbook", &stream);
    assert_eq!(refused(&book, "A", ""), ReadError::InvalidHeader);
}

#[test]
fn shared_strings_go_on_over_records_in_either_width() {
    // "abéế", a string with formatting, an empty one and one in many pieces.
    let first = [&[0; 8][..], &[4, 0, 0, b'a', b'b']].concat();
    let mut strings = record(0x00FC, &first);
    strings.extend(record(0x003C, &[0, 0xE9]));
    let mut rest = vec![1, 0xBF, 0x1E];
    rest.extend([2, 0, 8 | 4, 1, 0, 3, 0, 0, 0, b'x', b'y', 1, 2, 3]);
    strings.extend(record(0x003C, &rest));
    strings.extend(record(0x003C, &[4, 5, 6, 7, 0, 0, 0, 200, 0, 0]));
    strings.extend(record(0x003C, &[0, b'z']).repeat(200));
    let body = [
        record(0x0809, &[0, 6, 0x10, 0]),
        (0..5).flat_map(|n| shared(n, 0, n.into())).collect(),
        shared(5, 0, 0),
        record(0x000A, &[]),
    ]
    .concat();
    let book = old_stream(&[("Data", 0)], &strings, &body);
    let long = "z".repeat(200);
    assert_eq!(
        shown(&read(&book, "Data", "").unwrap()),
        [["abéế"], ["xy"], [""], [&long], [""], ["abéế"]]
    );
}

/// More cells than the library gets at once keep their places and values.
#[test]
fn a_large_old_sheet_is_read_in_parts() {
    let mut cells = Vec::new();
    for row in 0..20_000 {
        cells.extend(number(row, 0, 0, f64::from(row) + 0.5));
        // Three numbers in one record: 100, 200 and 300 times the row.
        let mut many = [row, 1].map(u16::to_le_bytes).concat();
        for times in 1..=3 {
            many.extend([0, 0]);
            many.extend((((u32::from(row) * times * 100) << 2) | 2).to_le_bytes());
        }
        many.extend(3_u16.to_le_bytes());
        cells.extend(record(0x00BD, &many));
        cells.extend(shared(row, 4, 0));
    }
    // The header needs names that differ.
    cells.extend((0..5).flat_map(|n| number(0, n, 0, f64::from(n) + 7.0)));
    let book = xls(&[("Data", cells)], &["same"]);
    let table = read(&book, "Data", "").unwrap();
    assert_eq!(table.columns, ["7", "8", "9", "10", "11"]);
    assert_eq!(table.rows.len(), 19_999);
    for (row, n) in table.rows.iter().zip(1_u32..) {
        let numbers = [1, 2, 3].map(|times| (n * times * 100).to_string());
        assert_eq!(row.cells[0], format!("{n}.5"));
        assert_eq!(row.cells[1..4], numbers);
        assert_eq!(row.cells[4], "same");
    }
    // A range that cuts through the record of three numbers.
    let part = read(&book, "Data", "C1:C3").unwrap();
    assert_eq!(shown(&part), [["9"], ["200"], ["400"]]);
}

#[test]
fn a_damaged_file_never_ends_the_application() {
    let good = [
        xlsx(&[("Data", &rows(&[&["A", "B"], &["1", "2"]]))], &["x"]),
        xls(
            &[("Data", [shared(0, 0, 0), number(1, 0, 0, 1.0)].concat())],
            &["x"],
        ),
    ];
    for book in good {
        assert!(read(&book, "Data", "").is_ok());
        for cut in (0..book.len()).step_by(97) {
            let _ = read(&book[..cut], "Data", "");
        }
        let mut seed = 7_u32;
        for _ in 0..300 {
            let mut bad = book.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = seed as usize % bad.len();
                bad[at] = (seed >> 24) as u8;
            }
            let _ = read(&bad, "Data", "");
        }
    }
    for bytes in [&b""[..], b"Name,Count\n", b"PK\x03\x04", &[0; 600]] {
        assert_eq!(refused(bytes, "Data", ""), ReadError::InvalidWorkbook);
    }
    // A workbook with a password is another container without this stream.
    let locked = compound("EncryptedPackage", b"synthetic");
    assert_eq!(refused(&locked, "Data", ""), ReadError::InvalidWorkbook);
}

#[test]
fn stop_at_any_point_ends_the_read() {
    for book in [
        xlsx(&[("Data", &rows(&[&["A"], &["1"]]))], &["x"]),
        xls(&[("Data", number(0, 0, 0, 1.0))], &["x"]),
    ] {
        let polls = Cell::new(0_usize);
        let count = || {
            polls.set(polls.get() + 1);
            Ok(())
        };
        assert!(sheet(&book, "Data", None, &count).is_ok());
        let all = polls.get();
        assert!(all > 20, "{all}");
        for last in 0..all {
            polls.set(0);
            let stop = || {
                polls.set(polls.get() + 1);
                if polls.get() > last {
                    return Err(ReadError::Wait(WaitError::Cancelled));
                }
                Ok(())
            };
            assert_eq!(
                sheet(&book, "Data", None, &stop).unwrap_err(),
                ReadError::Wait(WaitError::Cancelled),
                "after {last} checks"
            );
            assert!(polls.get() <= last + 2, "worked on after Stop");
        }
    }
}

#[test]
fn a_cell_keeps_no_more_memory_than_its_text() {
    let row = r#"<row><c t="s"><v>1</v></c><c><v>1.5</v></c><c t="b"><v>1</v></c><c s="2"><v>46014.5</v></c></row>"#;
    let names = r#"<row><c t="s"><v>0</v></c><c><v>1</v></c><c><v>2</v></c><c><v>3</v></c></row>"#;
    let new = xlsx(
        &[("Data", &(names.to_owned() + &row.repeat(9)))],
        &["Name", "a &lt; b"],
    );
    let mut cells = vec![shared(0, 0, 0)];
    cells.extend((1..4).map(|n| number(0, n, 0, n.into())));
    for row in 1..10 {
        cells.extend([shared(row, 0, 1), number(row, 1, 0, 1.5)]);
        cells.push(record(0x0205, &[at(row, 2, 0), vec![1, 0]].concat()));
        cells.push(number(row, 3, 2, 46014.5));
    }
    let old = xls(&[("Data", cells.concat())], &["Name", "a < b"]);
    for book in [new, old] {
        let table = read(&book, "Data", "").unwrap();
        assert_eq!(
            shown(&table)[9],
            ["a < b", "1.5", "TRUE", "2025-12-23 12:00:00"]
        );
        assert_eq!(table.rows.capacity(), 9);
        for cell in table.rows.iter().flat_map(|row| row.cells.iter()) {
            assert_eq!(cell.capacity(), cell.len(), "{cell}");
        }
    }
}

/// Review: tags in any order, also where they make no sense. A part is refused,
/// or its strings are those of the library. (Until they were read here, the
/// memory that the library needs for them was counted instead.)
#[test]
fn the_count_of_strings_is_never_below_the_library() {
    const TAGS: [&str; 22] = [
        "<si>",
        "</si>",
        "<si/>",
        "<t>",
        "</t>",
        "<t/>",
        "<r>",
        "</r>",
        "<rPh>",
        "</rPh>",
        "<rPh/>",
        "<v>",
        "</v>",
        "<is>",
        "</is>",
        "<p:t>",
        "</p:t>",
        "</sst>",
        "abcdefgh",
        "&amp;",
        "_x0041_",
        "<![CDATA[<t>]]>",
    ];
    let mut random = Random(0x5EED_0004_5EED_0004);
    let (mut read, mut same) = (0, 0);
    for _ in 0..10_000 {
        let strings: String = (0..=random.below(14))
            .map(|_| TAGS[random.below(TAGS.len())])
            .collect();
        let inside = format!("a</t></si>{strings}</t></si><si><t>b");
        let part = format!("<sst><si><t>{inside}</t></si></sst>");
        let held = |index: usize| {
            let cell = format!(r#"<row><c t="s"><v>{index}</v></c></row>"#);
            let bytes = xlsx(&[("Data", &cell)], &[&inside]);
            let mut book = calamine::Xlsx::new(Cursor::new(bytes)).ok()?;
            let mut cells = book.worksheet_cells_reader("Data").ok()?;
            match cells.next_cell().ok()??.get_value() {
                DataRef::SharedString(text) => Some((*text).to_owned()),
                _ => None,
            }
        };
        let library: Vec<String> = (0..).map_while(held).collect();
        read += usize::from(!library.is_empty());
        if let Ok(ours) = strings_of(&part) {
            assert_eq!(ours, library, "{strings}");
            same += 1;
        }
    }
    println!("{read} parts that the library reads, {same} read here, all the same");
    assert!(read > 1000 && same > 0);
}

fn strings_of(part: &str) -> Result<Vec<String>, ReadError> {
    let strings = xlsx::Strings::read(part.as_bytes(), part.len(), &|| Ok(()))?;
    let texts = (0..).map_while(|index| strings.get(index));
    Ok(texts.map(str::to_owned).collect())
}

/// The same sequence every time.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }

    fn of<'a>(&mut self, some: &[&'a str]) -> &'a str {
        some[self.below(some.len())]
    }
}

type Cells = Vec<((u32, u32), String)>;

/// Of two texts for one place the last counts, and empty ones are not there.
fn settled(mut grid: Grid) -> Cells {
    grid.settle(&|| Ok(())).unwrap();
    let text = |cell: &Place| (cell.at, grid.texts[cell.text()].to_owned());
    grid.cells.iter().map(text).collect()
}

/// The sheet Data as calamine alone reads it.
fn by_library(bytes: &[u8], sheet: &str) -> Result<Cells, String> {
    let read = || {
        let mut book = calamine::Xlsx::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let mut cells = book
            .worksheet_cells_reader(sheet)
            .map_err(|e| e.to_string())?;
        let mut found = std::collections::BTreeMap::new();
        while let Some(cell) = cells.next_cell().map_err(|e| e.to_string())? {
            if !matches!(cell.get_value(), DataRef::Empty) {
                let text = text(cell.get_value().clone().into());
                found.insert(cell.get_position(), text);
            }
        }
        found.retain(|_, text| !text.is_empty());
        Ok(found.into_iter().collect())
    };
    catch_unwind(read).unwrap_or(Err("the library ended".into()))
}

fn by_us(bytes: &[u8], sheet: &str) -> Result<Cells, ReadError> {
    let refused = Cell::new(None);
    let mut grid = Grid::new(None);
    let reader = Checked {
        bytes: Cursor::new(bytes),
        check: &|| Ok(()),
        refused: &refused,
    };
    xlsx::read(reader, sheet, &mut grid, &|| Ok(()))?;
    Ok(settled(grid))
}

/// Letters as a file can have them between two tags.
fn letters(random: &mut Random) -> String {
    const PARTS: [&str; 16] = [
        "a",
        "Tên",
        " ",
        "\n",
        "\r\n",
        "&amp;",
        "&#x1EBF;",
        "&#10;",
        "_x0041_",
        "_xD83D__xDCF7_",
        "_xD83D_",
        "_x00G1_",
        "<!-- > -->",
        "<?a b?>",
        "<![CDATA[ <t> ]]>",
        "7",
    ];
    (0..random.below(4)).map(|_| random.of(&PARTS)).collect()
}

/// Tags and letters of one string, as the schema allows them.
fn string(random: &mut Random, name: &str, out: &mut Vec<String>) {
    let prefix = random.of(&["", "", "", "x:"]);
    let words = |random: &mut Random, out: &mut Vec<String>| {
        let space = random.of(&["", "", " xml:space=\"preserve\"", " a='>'"]);
        out.push(format!("<{prefix}t{space}>"));
        out.push(letters(random));
        out.push(format!("</{prefix}t>"));
    };
    out.push(format!("<{prefix}{name}>"));
    for _ in 0..random.below(4) {
        match random.below(6) {
            0 | 1 => words(random, out),
            2 => {
                out.push(format!("<{prefix}r>"));
                if random.below(2) == 0 {
                    out.push("<rPr><b/><rFont val=\"A\"/></rPr>".into());
                }
                words(random, out);
                out.push(format!("</{prefix}r>"));
            }
            3 => {
                out.push(format!("<{prefix}rPh sb=\"0\" eb=\"1\">"));
                words(random, out);
                out.push(format!("</{prefix}rPh>"));
            }
            4 => out.push("<phoneticPr fontId=\"1\"/>".into()),
            _ => out.push(format!("<{prefix}t/>")),
        }
    }
    out.push(format!("</{prefix}{name}>"));
}

fn sheet_data(random: &mut Random, out: &mut Vec<String>) {
    for row in 0..=random.below(3) {
        let place = random.below(3) > 0;
        out.push(if place {
            format!("<row r=\"{}\">", row + 1)
        } else {
            "<row>".into()
        });
        for _ in 0..random.below(4) {
            let kind = random.of(&["", "n", "s", "str", "b", "e", "d", "inlineStr"]);
            let mut cell = "<c".to_owned();
            if random.below(2) == 0 {
                cell += &format!(" r=\"{}{}\"", random.of(&["A", "B", "c", "AA"]), row + 1);
            }
            if random.below(3) == 0 {
                cell += &format!(" s=\"{}\"", random.below(7));
            }
            if !kind.is_empty() {
                cell += &format!(" t=\"{kind}\"");
            }
            out.push(cell + ">");
            if random.below(4) == 0 {
                out.extend(["<f>".into(), "A1&amp;B1".into(), "</f>".into()]);
            }
            let value = match kind {
                "s" => random.of(&["0", "1", " 1 "]).to_owned(),
                "b" => random.of(&["0", "1", "true", ""]).to_owned(),
                "" | "n" => random.of(&["1", "0.1", "45000.5", "1e3", " 7 ", ""]).into(),
                "e" => random.of(&["#N/A", "#DIV/0!", "#ODD!"]).to_owned(),
                _ => letters(random).replace("<![CDATA[ <t> ]]>", ""),
            };
            if kind == "inlineStr" {
                string(random, "is", out);
            } else if random.below(8) > 0 {
                out.extend(["<v>".into(), value, "</v>".into()]);
            }
            out.push("</c>".into());
        }
        out.push("</row>".into());
    }
}

/// Take a piece away, write it twice, put it elsewhere, or add another one.
fn damage(random: &mut Random, pieces: &mut Vec<String>) {
    const MORE: [&str; 44] = [
        "<si>",
        "</si>",
        "<si/>",
        "<t>",
        "</t>",
        "<t/>",
        "<r>",
        "</r>",
        "<rPh>",
        "</rPh>",
        "<rPr>",
        "</rPr>",
        "<v>",
        "</v>",
        "<v/>",
        "<f>",
        "</f>",
        "<f/>",
        "<is>",
        "</is>",
        "<is/>",
        "<c>",
        "</c>",
        "<c/>",
        "<row>",
        "</row>",
        "<row/>",
        "<sst>",
        "</sst>",
        "<sheetData>",
        "</sheetData>",
        "<x:t>",
        "</x:v>",
        "<extLst>",
        "</extLst>",
        "<!-->",
        "-->",
        "<![CDATA[",
        "]]>",
        "&",
        "<c r=\"A1\" r=\"B1\">",
        "<t a b=\"\">",
        "9",
        "<c t=\"x\">",
    ];
    let at = random.below(pieces.len() + 1);
    match random.below(4) {
        0 if at < pieces.len() => drop(pieces.remove(at)),
        1 if at < pieces.len() => pieces.insert(at, pieces[at].clone()),
        2 if at < pieces.len() => {
            let piece = pieces.remove(at);
            pieces.insert(random.below(pieces.len() + 1), piece);
        }
        _ => pieces.insert(at, random.of(&MORE).to_owned()),
    }
}

/// Files made from the schema, most of them with random damage. Each is refused
/// or gives the cells that the library alone gives. None without damage is
/// refused.
#[test]
fn every_workbook_is_refused_or_read_as_by_the_library() {
    const FILES: usize = 32_000;
    const THREADS: usize = 8;
    let round = |thread: usize| {
        let mut random = Random(0x5EED_0005_5EED_0005 + thread as u64);
        let (mut same, mut refused, mut more) = (0, 0, Vec::new());
        for _ in 0..FILES / THREADS {
            let (mut strings, mut data) = (Vec::new(), Vec::new());
            string(&mut random, "si", &mut strings);
            string(&mut random, "si", &mut strings);
            sheet_data(&mut random, &mut data);
            let harm = random.below(4);
            for _ in 0..harm {
                let part = if random.below(2) == 0 {
                    &mut strings
                } else {
                    &mut data
                };
                damage(&mut random, part);
            }
            let (strings, data) = (strings.concat(), data.concat());
            // The sample puts each string into `<si><t>`.
            let bytes = xlsx(&[("Data", &data)], &[&format!("</t></si>{strings}<si><t>")]);
            let what = format!("{strings}\n{data}");
            match (by_us(&bytes, "Data"), by_library(&bytes, "Data")) {
                (Ok(ours), Ok(library)) => {
                    assert_eq!(ours, library, "{what}");
                    same += 1;
                }
                (Ok(_), Err(reason)) => more.push((reason, what)),
                (Err(reason), library) => {
                    assert!(harm > 0, "{reason:?}, {library:?}: {what}");
                    refused += 1;
                }
            }
        }
        (same, refused, more)
    };
    let all: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS)
            .map(|thread| scope.spawn(move || round(thread)))
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let same: usize = all.iter().map(|part| part.0).sum();
    let refused: usize = all.iter().map(|part| part.1).sum();
    let more: Vec<_> = all.iter().flat_map(|part| &part.2).collect();
    println!(
        "{same} the same, {refused} refused, {} only read here",
        more.len()
    );
    for (reason, what) in more.iter().take(5) {
        println!("the library: {reason}\n{what}");
    }
    assert!(same > FILES / 4 && refused > FILES / 4);
    // The schema allows an extension in a cell, which the library does not know.
    let odd = more
        .iter()
        .find(|(reason, _)| !reason.contains("v, f, or is"));
    assert_eq!(odd, None);
}

/// Each of these once let a text past the count that ran before the library.
#[test]
fn letters_in_other_places_refuse_the_workbook() {
    let cell = r#"<row><c t="s"><v>0</v></c></row>"#;
    let good = xlsx(&[("Data", cell)], &["Name"]);
    assert!(read(&good, "Data", "").is_ok());
    let long = "y".repeat(1000);
    for strings in [
        format!("<si><v></v></si><si><t>{long}</t></si>"),
        format!("<si><a></a></si><si><t>{long}</t></si>"),
        format!("<si><t>a<t>{long}</t></t></si>"),
        format!("<si><rPr><t>{long}</t></rPr></si>"),
        format!("<si><extLst><ext><t>{long}</t></ext></extLst></si>"),
        format!("<si>{long}</si>"),
        format!("<t>{long}</t>"),
        "<si><t a b=\"\">a</t></si>".into(),
        "<si><t a='1' a='2'>a</t></si>".into(),
        "<sst><si/></sst>".into(),
        "</sst><sst>".into(),
        "</sst>a<sst>".into(),
    ] {
        let injected = format!("Name</t></si>{strings}<si><t>");
        let book = xlsx(&[("Data", cell)], &[&injected]);
        assert_eq!(
            refused(&book, "Data", ""),
            ReadError::UnknownStructure,
            "{strings}"
        );
    }
    for data in [
        format!("<c t=\"inlineStr\"><f><v></v></f><is><t>{long}</t></is></c>"),
        format!("<c t=\"inlineStr\"><is><t>{long}</t></is><is><t>a</t></is></c>"),
        format!("<c t=\"str\"><v>{long}</v><f>1</f></c>"),
        format!("<c t=\"str\"><v>a<v>{long}</v></v></c>"),
        format!("<c>{long}</c>"),
        format!("<c><t>{long}</t></c>"),
        "<c><v>4<![CDATA[2]]></v></c>".into(),
        "<c><v>4<!-- -->2</v></c>".into(),
        "<c><v>&#52;</v></c>".into(),
        "<c t=\"odd\"><v>4</v></c>".into(),
        "<c r=\"A1\" r=\"B1\"><v>4</v></c>".into(),
        "<c r=\"1\"><v>4</v></c>".into(),
        "<c s=\"a\"><v>4</v></c>".into(),
        "<row><c/></row>".into(),
        format!("<is><t>{long}</t></is>"),
        long.clone(),
    ] {
        let book = xlsx(&[("Data", &format!("<row>{data}</row>"))], &["Name"]);
        assert_eq!(
            refused(&book, "Data", ""),
            ReadError::UnknownStructure,
            "{data}"
        );
    }
}

/// The library says which parts are the sheet and the strings, whatever they
/// are called.
#[test]
fn the_parts_of_a_workbook_can_have_other_names() {
    let good = xlsx(
        &[
            ("Other", r#"<row><c t="s"><v>1</v></c></row>"#),
            (
                "Data",
                r#"<row><c t="s"><v>0</v></c></row><row><c s="1"><v>45000</v></c></row>"#,
            ),
        ],
        &["Day", "x"],
    );
    let mut old = ZipArchive::new(Cursor::new(&good[..])).unwrap();
    let mut parts = Vec::new();
    for index in 0..old.len() {
        let mut part = old.by_index(index).unwrap();
        let mut bytes = Vec::new();
        part.read_to_end(&mut bytes).unwrap();
        let name = String::from_utf8(part.name_raw().to_vec()).unwrap();
        let name = match name.as_str() {
            "xl/worksheets/sheet2.xml" => "XL\\Second.xml".to_owned(),
            "xl/sharedStrings.xml" => "xl/SharedStrings.XML".to_owned(),
            _ => name,
        };
        let text = String::from_utf8(bytes).unwrap();
        parts.push((name, text.replace("worksheets/sheet2.xml", "second.xml")));
    }
    parts.push((
        "old/sharedStrings.xml".into(),
        "<sst><si><t>wrong</t></si></sst>".into(),
    ));
    let parts: Vec<_> = parts
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_bytes()))
        .collect();
    let table = read(&archive(&parts), "Data", "").unwrap();
    assert_eq!(shown(&table), [["Day"], ["2023-03-15"]]);
}

/// Empty texts take the place of values, without any bound on their number.
#[test]
fn many_empty_texts_do_not_grow_the_memory() {
    let mut grid = Grid::new(None);
    grid.add((9, 9), "last");
    grid.add((0, 0), "gone");
    for _ in 0..3 {
        for row in 0..MAX_TABLE_CELLS as u32 / 5 {
            grid.clear((row % 9, row), &|| Ok(())).unwrap();
        }
        assert!(grid.cells.len() < MAX_TABLE_CELLS / 2);
    }
    assert_eq!(settled(grid), [((9, 9), "last".to_owned())]);
}

/// The library reads some parts as they are, so tags have limits in all.
#[test]
fn tags_have_limits_in_every_part() {
    let nested = |depth: usize| "<a>".repeat(depth) + &"</a>".repeat(depth);
    let named = |length: usize| format!("<{}/>", "n".repeat(length));
    let attributes = |count: usize| {
        let all: String = (0..count).map(|n| format!(" a{n}=''")).collect();
        format!("<a{all}/>")
    };
    // Each stands inside the root, and among the strings inside `extLst` too.
    // Styles have at most 1 MiB in all.
    let cases = [
        (nested(254), nested(256)),
        (named(1_000_000), named(1024 * 1024 + 1)),
        (attributes(4096), attributes(4097)),
    ];
    let cells = r#"<row><c t="str"><v>Name</v></c></row><row><c t="s"><v>0</v></c></row>"#;
    let plain = xlsx(&[("Data", cells)], &["x"]);
    let mut seen = 0;
    for part in 0..ZipArchive::new(Cursor::new(&plain)).unwrap().len() {
        for (within, beyond) in &cases {
            let end = |more: &str| {
                let mut book = ZipArchive::new(Cursor::new(&plain)).unwrap();
                let mut parts = Vec::new();
                for index in 0..book.len() {
                    let mut entry = book.by_index(index).unwrap();
                    let name = String::from_utf8(entry.name_raw().to_vec()).unwrap();
                    let mut text = String::new();
                    entry.read_to_string(&mut text).unwrap();
                    if index == part {
                        // Before the cells, or at the end of another part.
                        let at = text
                            .find("<sheetData")
                            .or_else(|| text.rfind("</"))
                            .unwrap();
                        let strings = name.ends_with("sharedStrings.xml");
                        let more = if strings {
                            format!("<extLst>{more}</extLst>")
                        } else {
                            more.into()
                        };
                        text.insert_str(at, &more);
                    }
                    parts.push((name, text));
                }
                let parts: Vec<_> = parts
                    .iter()
                    .map(|(n, t)| (n.as_str(), t.as_bytes()))
                    .collect();
                read(&archive(&parts), "Data", "").map(|table| shown(&table).len())
            };
            let reason = end(beyond).unwrap_err();
            let styles = reason == ReadError::TooLarge && beyond.len() > MAX_STYLES;
            assert!(
                reason == ReadError::UnknownStructure || styles,
                "part {part}: {reason:?}"
            );
            assert_eq!(end(within), Ok(2), "part {part}");
            seen += 1;
        }
    }
    assert!(seen >= 15);
}
