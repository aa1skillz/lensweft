//! Review of the reader for .xls that walks the records itself: the same tables
//! as the library alone gives, on generated workbooks, and only named refusals
//! for damaged ones. Every seed is fixed.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/old_workbook.rs"]
mod old_workbook;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use calamine::{Data, ExcelDateTime, Reader, Xls, XlsOptions};
use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use old_workbook::{at, compound, number, record, shared};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    io::Cursor,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::Mutex,
    time::{Duration, Instant},
};
use tables::*;

struct One<'a>(&'a [u8]);

impl FileHost for One<'_> {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(self.0.to_vec())
    }
}

type Shown = Vec<Vec<String>>;

fn ours(bytes: &[u8]) -> Result<Shown, Terminal> {
    ours_until(bytes, &StopSignal::default())
}

fn ours_until(bytes: &[u8], stop: &StopSignal) -> Result<Shown, Terminal> {
    let path = literal("FilePath", json!("a.xls"));
    let report = Run {
        wire: &wire(
            &[("out", "DataTable", "output")],
            vec![read_from("read", "excel.read_file", path, "out")],
        ),
        columns: &[],
        files: &One(bytes),
        stop,
        inputs: HashMap::new(),
    }
    .report();
    match report.outputs.first() {
        Some((_, Value::Table(table))) => {
            let mut all = vec![table.columns().map(|c| c.name.to_owned()).collect()];
            all.extend(table.rows().iter().map(|row| row.cells().to_vec()));
            Ok(all)
        }
        _ => Err(report.terminal),
    }
}

fn decimal(number: f64) -> String {
    match format!("{number:.14e}").parse::<f64>() {
        Ok(0.0) => "0".into(),
        Ok(rounded) if rounded.is_finite() => rounded.to_string(),
        _ => "#NUM!".into(),
    }
}

fn date(time: &ExcelDateTime) -> String {
    let days = time.as_f64();
    if !(0.0..2_958_466.0).contains(&days) {
        return decimal(days);
    }
    let (y, m, d, hour, minute, second, milli) = time.to_ymd_hms_milli();
    let mut clock = format!("{hour:02}:{minute:02}:{second:02}");
    if milli != 0 {
        clock += &format!(".{milli:03}");
    }
    match (days < 1.0, clock == "00:00:00") {
        (true, _) => clock,
        (_, true) => format!("{y:04}-{m:02}-{d:02}"),
        _ => format!("{y:04}-{m:02}-{d:02} {clock}"),
    }
}

/// What the library alone makes of sheet Data. None if it refuses the file.
fn library(bytes: &[u8]) -> Option<Shown> {
    let read = || {
        let mut options = XlsOptions::default();
        // It counts the free places between cells too.
        options.max_cells = 8_000_000;
        let why = |error| eprintln!("the library: {error:?}");
        let mut book = Xls::new_with_options(Cursor::new(bytes), options)
            .map_err(why)
            .ok()?;
        book.worksheet_range("Data").map_err(why).ok()
    };
    let range = catch_unwind(AssertUnwindSafe(read)).ok()??;
    let (top, left) = range.start()?;
    let mut cells = BTreeMap::new();
    for (row, column, value) in range.used_cells() {
        let text = match value {
            Data::Empty => String::new(),
            Data::String(text) => text.clone(),
            Data::Int(number) => number.to_string(),
            Data::Float(number) => decimal(*number),
            Data::Bool(true) => "TRUE".into(),
            Data::Bool(false) => "FALSE".into(),
            Data::DateTime(time) if time.is_duration() => return None,
            Data::DateTime(time) => date(time),
            Data::Error(error) => error.to_string(),
            other => panic!("{other:?}"),
        };
        if !text.is_empty() {
            cells.insert((top as usize + row, left as usize + column), text);
        }
    }
    let rows = cells.keys().map(|at| at.0);
    let columns = cells.keys().map(|at| at.1);
    let (top, bottom) = (rows.clone().min()?, rows.max()?);
    let (left, right) = (columns.clone().min()?, columns.max()?);
    let cell = |at| cells.get(&at).cloned().unwrap_or_default();
    let row = |row| (left..=right).map(move |column| cell((row, column)));
    Some((top..=bottom).map(|n| row(n).collect()).collect())
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 11).unwrap() % limit
    }

    fn small(&mut self, limit: u16) -> u16 {
        u16::try_from(self.below(limit.into())).unwrap()
    }
}

/// UTF-16 units: narrow, wide, and pairs for one character.
fn units(random: &mut Random, most: usize) -> Vec<u16> {
    let length = random.below(most + 1);
    let narrow = random.below(2) == 0;
    let mut units = Vec::new();
    for _ in 0..length {
        let letter = match random.below(if narrow { 3 } else { 6 }) {
            0 => 'é',
            1 | 2 => char::from(b'a' + u8::try_from(random.below(26)).unwrap()),
            3 => 'ế',
            4 => '🧵',
            _ => '日',
        };
        units.extend(letter.encode_utf16(&mut [0; 2]).iter());
    }
    units
}

/// The shared strings, cut into records at any place where a cut is allowed:
/// also between the two units of a character, in formatting and in phonetics.
struct Strings {
    parts: Vec<Vec<u8>>,
}

impl Strings {
    fn cut(&mut self, random: &mut Random, one_in: usize) -> bool {
        let cut = random.below(one_in) == 0;
        if cut {
            self.parts.push(Vec::new());
        }
        cut
    }

    fn put(&mut self, bytes: &[u8]) {
        self.parts.last_mut().unwrap().extend(bytes);
    }

    fn add(&mut self, random: &mut Random, units: &[u16], one_in: usize) {
        let narrow = |rest: &[u16]| rest.iter().all(|unit| *unit < 256);
        self.cut(random, one_in);
        let runs = random.below(3) * random.below(2);
        let phonetic = random.below(12) * random.below(2);
        let mut wide = !narrow(units) || random.below(3) == 0;
        let flags = u8::from(wide) | u8::from(phonetic > 0) << 2 | u8::from(runs > 0) << 3;
        self.put(&u16::try_from(units.len()).unwrap().to_le_bytes());
        self.put(&[flags]);
        if runs > 0 {
            self.put(&u16::try_from(runs).unwrap().to_le_bytes());
        }
        if phonetic > 0 {
            self.put(&u32::try_from(phonetic).unwrap().to_le_bytes());
        }
        for (n, unit) in units.iter().enumerate() {
            if self.cut(random, one_in) {
                wide = !narrow(&units[n..]) || random.below(2) == 0;
                self.put(&[u8::from(wide)]);
            }
            let bytes = unit.to_le_bytes();
            self.put(if wide { &bytes } else { &bytes[..1] });
        }
        for n in 0..runs * 4 + phonetic {
            self.cut(random, one_in);
            self.put(&[u8::try_from(n + 1).unwrap()]);
        }
    }

    fn records(&self) -> Vec<u8> {
        let parts = self.parts.iter().enumerate();
        parts
            .flat_map(|(n, part)| record(if n == 0 { 0x00FC } else { 0x003C }, part))
            .collect()
    }
}

struct Kind {
    /// BIFF5 has single bytes in a code page and no shared strings.
    code_page: Option<u16>,
    strings: u16,
}

fn label(random: &mut Random, kind: &Kind) -> Vec<u8> {
    let count = |n: usize| u16::try_from(n).unwrap().to_le_bytes().to_vec();
    if kind.code_page.is_some() {
        let words: [&[u8]; 4] = [
            b"plain",
            &[0x93, 0xFA, 0x96, 0x7B],
            &[0xCF, 0xF0, 0xE8],
            b"x",
        ];
        let word = words[random.below(4)];
        return [count(word.len()), word.to_vec()].concat();
    }
    let units = units(random, 12);
    let wide = units.iter().any(|unit| *unit > 255) || random.below(2) == 0;
    let mut all = [count(units.len()), vec![u8::from(wide)]].concat();
    for unit in units {
        let bytes = unit.to_le_bytes();
        all.extend(if wide { &bytes[..] } else { &bytes[..1] });
    }
    all
}

fn value(random: &mut Random) -> f64 {
    let whole = f64::from(random.small(60_000));
    whole + [0.0, 0.5, 0.25, 0.1][random.below(4)]
}

/// One cell, or some in one record, from this place on.
fn cell(random: &mut Random, kind: &Kind, row: u16, column: u16) -> Vec<u8> {
    let start = at(row, column, random.small(7));
    let formula = |value: &[u8; 8]| {
        record(
            0x0006,
            &[&start[..], value, &[0; 6], &[3, 0, 0x1E, 1, 0]].concat(),
        )
    };
    let rk = |random: &mut Random| {
        let number = u32::from(random.small(60_000));
        ((number << 2) | [0b10, 0b11][random.below(2)]).to_le_bytes()
    };
    match random.below(13) {
        0 => record(0x0203, &[&start[..], &value(random).to_le_bytes()].concat()),
        1 => record(0x027E, &[&start[..], &rk(random)].concat()),
        2 => {
            let count = random.small(4) + 1;
            let mut all = start[..4].to_vec();
            for _ in 0..count {
                all.extend(random.small(7).to_le_bytes());
                all.extend(rk(random));
            }
            all.extend((column + count - 1).to_le_bytes());
            record(0x00BD, &all)
        }
        3..=5 if kind.strings > 0 => shared(row, column, random.small(kind.strings + 1).into()),
        3..=6 => record(0x0204, &[&start[..], &label(random, kind)].concat()),
        7 => record(
            0x00D6,
            &[&start[..], &label(random, kind), &[1, 0, 0, 0]].concat(),
        ),
        8 => record(
            0x0205,
            &[&start[..], &[[0, 1][random.below(2)], 0]].concat(),
        ),
        9 => record(
            0x0205,
            &[&start[..], &[[0x07, 0x2A, 0x17][random.below(3)], 1]].concat(),
        ),
        10 => match random.below(4) {
            0 => formula(&value(random).to_le_bytes()),
            1 => formula(&[1, 0, 1, 0, 0, 0, 0xFF, 0xFF]),
            2 => formula(&[2, 0, 0x2A, 0, 0, 0, 0xFF, 0xFF]),
            _ => formula(&[3, 0, 0, 0, 0, 0, 0xFF, 0xFF]),
        },
        11 => {
            let mut all = formula(&[0, 0, 0, 0, 0, 0, 0xFF, 0xFF]);
            if random.below(2) == 0 {
                // A shared formula stands between the cell and its text.
                all.extend(record(0x04BC, &[0; 12]));
            }
            all.extend(record(0x0207, &label(random, kind)));
            all
        }
        _ => record(0x0201, &start),
    }
}

/// A stream with several sheets in any order. Data has a header in row 0 and
/// each other place once.
fn stream(random: &mut Random, rows: u16, columns: u16, one_in: usize) -> Vec<u8> {
    let old = random.below(4) == 0;
    let code_page = old.then(|| [1252, 1251, 932][random.below(3)]);
    let kind = Kind {
        code_page,
        strings: if old { 0 } else { random.small(30) },
    };
    let begin = |sheet: u8| record(0x0809, &[0, if old { 5 } else { 6 }, sheet, 0]);
    let mut globals = begin(5);
    let page: u16 = code_page.unwrap_or(1200);
    globals.extend(record(0x0042, &page.to_le_bytes()));
    globals.extend(record(0x0022, &[u8::try_from(random.below(2)).unwrap(), 0]));
    let format = |text: &[u8]| {
        let length = u16::try_from(text.len()).unwrap().to_le_bytes().to_vec();
        let flag: &[u8] = if old { &[] } else { &[0] };
        [&164_u16.to_le_bytes()[..], &length, flag, text].concat()
    };
    globals.extend(record(0x041E, &format(b"yyyy\\-mm\\-dd")));
    for number in [0_u16, 14, 22, 21, 164, 2] {
        let style = [&[0, 0][..], &number.to_le_bytes(), &[0; 16]].concat();
        globals.extend(record(0x00E0, &style));
    }
    let mut strings = Strings {
        parts: vec![vec![0; 8]],
    };
    for _ in 0..kind.strings {
        let units = units(random, 40);
        strings.add(random, &units, one_in);
    }
    let mut names = vec!["Data", "Other", "Third"];
    names.truncate(random.below(3) + 1);
    let by = random.below(names.len());
    names.rotate_left(by);
    let bodies: Vec<Vec<u8>> = names
        .iter()
        .map(|name| {
            let mut body = begin(0x10);
            body.extend(record(0x0200, &[0; 14]));
            for column in 0..columns {
                body.extend(number(0, column, 0, f64::from(column) + 100.0));
            }
            let (rows, columns) = if *name == "Data" {
                (rows, columns)
            } else {
                (3, 3)
            };
            for row in 1..rows {
                let mut column = 0;
                while column < columns {
                    if random.below(5) > 0 {
                        // Four numbers fit in the free columns behind the last.
                        body.extend(cell(random, &kind, row, column));
                    }
                    // The most that one record can fill.
                    column += 5;
                }
                if random.below(20) == 0 {
                    body.extend(begin(0x20));
                    body.extend(cell(random, &kind, row, 0));
                    body.extend(record(0x000A, &[]));
                }
            }
            body.extend(record(0x000A, &[]));
            body
        })
        .collect();
    // The bodies stand in the opposite order of the names.
    let sizes: Vec<_> = bodies.iter().map(Vec::len).collect();
    let all = |first: usize| {
        let mut all = globals.clone();
        for (n, name) in names.iter().enumerate() {
            let start = first + sizes[n + 1..].iter().sum::<usize>();
            let start = u32::try_from(start).unwrap().to_le_bytes();
            // Hidden states and the kind chart are only labels here.
            let state = [u8::try_from(n % 3).unwrap(), [0, 2][n % 2]];
            let length = u8::try_from(name.len()).unwrap();
            let flag: &[u8] = if old { &[] } else { &[0] };
            all.extend(record(
                0x0085,
                &[&start[..], &state, &[length], flag, name.as_bytes()].concat(),
            ));
        }
        if kind.strings > 0 {
            all.extend(strings.records());
        }
        all.extend(record(0x000A, &[]));
        all
    };
    let mut out = all(all(0).len());
    bodies.iter().rev().for_each(|body| out.extend(body));
    out
}

#[test]
fn generated_workbooks_give_the_tables_of_the_library() {
    let mut random = Random(0x5EED_0001_5EED_0001);
    let mut compared = 0;
    for n in 0..400 {
        // From a cut at nearly every byte to almost none.
        let one_in = [2, 5, 40, 1000][n % 4];
        let bytes = compound("Workbook", &stream(&mut random, 30, 10, one_in));
        let ours = ours(&bytes);
        let Some(expected) = library(&bytes) else {
            println!(
                "workbook {n}, a cut in {one_in}: only the run, {}",
                ours.is_ok()
            );
            continue;
        };
        assert_eq!(ours, Ok(expected), "workbook {n}");
        compared += 1;
    }
    // More cells than two parts of 65,536.
    let bytes = compound("Workbook", &stream(&mut random, 60_000, 15, 40));
    let expected = library(&bytes).expect("the library reads it");
    let cells = expected.iter().flatten().filter(|c| !c.is_empty()).count();
    println!("{compared} workbooks, and one with {cells} cells");
    assert!(cells > 2 * 65_536);
    let ours = ours(&bytes).unwrap_or_else(|end| panic!("the large workbook: {end:?}"));
    let shape = |table: &Shown| (table.len(), table[0].len());
    assert_eq!(shape(&ours), shape(&expected));
    let differ = (0..ours.len()).find(|n| ours[*n] != expected[*n]);
    let rows = differ.map(|n| (n, &ours[n], &expected[n]));
    assert!(rows.is_none(), "run, then library: {rows:?}");
}

/// Whether the library only has empty cells where the run has a value.
fn emptied(ours: &Shown, library: &Shown) -> bool {
    let same = |(a, b): (&String, &String)| a == b || b.is_empty();
    let row =
        |(a, b): (&Vec<String>, &Vec<String>)| a.len() == b.len() && a.iter().zip(b).all(same);
    ours.len() == library.len() && ours.iter().zip(library).all(row)
}

/// Where this crate's own reader panicked. The run turns that into a refusal,
/// so it is only seen here.
static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[test]
fn damaged_workbooks_end_in_the_same_table_or_a_refusal() {
    std::panic::set_hook(Box::new(|info| {
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        if place.contains("lensweft-runtime/src/") {
            PANICS.lock().unwrap().push(format!("{info}"));
        } else if place.contains("/tests/") {
            // Other tests of this file run at the same time.
            eprintln!("{info}");
        }
    }));
    let mut random = Random(0x5EED_0002_5EED_0002);
    let (mut same, mut refused, mut over, mut different) = (0, 0, 0, Vec::new());
    let mut compare = |stream: &[u8], what: String| {
        let bytes = compound("Workbook", stream);
        match (ours(&bytes), library(&bytes)) {
            (Ok(a), Some(b)) if a == b => same += 1,
            // An empty text over a value has a test of its own below.
            (Ok(a), Some(b)) if emptied(&a, &b) => over += 1,
            (Ok(a), Some(b)) => different.push((what, a, b)),
            (Err(Terminal::Failed(Failure::File(_))), _) => refused += 1,
            (Err(other), _) => panic!("{what}: {other:?}"),
            // What the library refuses can be in a part that is not read.
            (Ok(_), None) => {}
        }
    };
    let small = stream(&mut random, 5, 10, 5);
    for end in 0..small.len() {
        compare(&small[..end], format!("cut at {end}"));
    }
    for n in 0..5000 {
        let mut stream = stream(&mut random, 4, 10, 8);
        for _ in 0..=random.below(3) {
            let at = random.below(stream.len());
            stream[at] = [0, 1, 0xFF, u8::try_from(random.below(256)).unwrap()][random.below(4)];
        }
        compare(&stream, format!("damage {n}"));
    }
    let _ = std::panic::take_hook();
    println!(
        "same {same}, refused {refused}, emptied by the library {over}, different {}",
        different.len()
    );
    for (what, a, b) in different.iter().take(6) {
        println!("{what}\n  run     {a:?}\n  library {b:?}");
    }
    let panics = PANICS.lock().unwrap();
    assert!(
        panics.is_empty(),
        "{} panics: {:?}",
        panics.len(),
        panics.first()
    );
    assert!(different.is_empty(), "{} tables differ", different.len());
}

fn one_sheet(strings: &[u8], cells: &[u8]) -> Vec<u8> {
    let begin = record(0x0809, &[0, 6, 5, 0]);
    let globals = |start: u32| {
        let name = [&start.to_le_bytes()[..], &[0, 0, 4, 0], b"Data"].concat();
        [
            &begin[..],
            &record(0x0085, &name),
            strings,
            &record(0x000A, &[]),
        ]
        .concat()
    };
    let start = u32::try_from(globals(0).len()).unwrap();
    let end = record(0x000A, &[]);
    compound(
        "Workbook",
        &[&globals(start)[..], &begin, cells, &end].concat(),
    )
}

#[test]
fn the_last_value_of_a_cell_counts_even_if_it_is_empty() {
    let strings = record(0x00FC, &[&[0; 8][..], &[0, 0, 0]].concat());
    let twice = [
        number(0, 0, 0, 1.0),
        number(1, 0, 0, 2.0),
        number(2, 0, 0, 3.0),
        shared(1, 0, 0),
    ];
    let bytes = one_sheet(&strings, &twice.concat());
    assert_eq!(ours(&bytes).ok(), library(&bytes));
}

/// With a password the contents of the records are encrypted, their kinds and
/// lengths are not. No such content may become a table.
#[test]
fn an_encrypted_workbook_is_refused() {
    let cells = |hide: &dyn Fn(usize, &mut [u8])| {
        let mut all = Vec::new();
        for row in 0..4 {
            let mut cell = number(row, 0, 0, f64::from(row) + 1.0);
            hide(all.len(), &mut cell[4..]);
            all.extend(cell);
        }
        all
    };
    let clear = cells(&|_, _| {});
    assert!(ours(&one_sheet(&[], &clear)).is_ok(), "without a password");
    for (name, content) in [
        ("rc4", [&[1, 0, 1, 0, 1, 0][..], &[0x5A; 48]].concat()),
        (
            "rc4 cryptoapi",
            [&[1, 0, 2, 0, 2, 0][..], &[0x5A; 120]].concat(),
        ),
    ] {
        let end = ours(&one_sheet(&record(0x002F, &content), &clear));
        println!("{name}: {end:?}");
        assert!(
            matches!(end, Err(Terminal::Failed(Failure::File(_)))),
            "{name}"
        );
    }
    // The older way: each byte is turned by three bits and combined with one
    // of 16 bytes made from the password. Some passwords are tried.
    let mut random = Random(0x5EED_0003_5EED_0003);
    let mut tables = Vec::new();
    for _ in 0..200 {
        let key: Vec<u8> = (0..16)
            .map(|_| u8::try_from(random.below(256)).unwrap())
            .collect();
        let hidden = cells(&|at, content| {
            let first = at + content.len();
            for (n, byte) in content.iter_mut().enumerate() {
                *byte = byte.rotate_left(3) ^ key[(first + n) % 16];
            }
        });
        let password = record(0x002F, &[0, 0, 0x34, 0x12, 0x78, 0x56]);
        tables.extend(ours(&one_sheet(&password, &hidden)).ok());
    }
    let first = tables.first().map(|table| (table.len(), table[0].len()));
    assert!(
        tables.is_empty(),
        "{} of 200 became tables, the first with {first:?} rows and columns",
        tables.len()
    );
}

/// One shared string whose phonetic data goes on over very many records, and
/// many cells that use it.
fn long_phonetics(records: u32, cells: u16) -> Vec<u8> {
    let string = [&[0; 8][..], &[1, 0, 4], &records.to_le_bytes(), b"x"].concat();
    let mut strings = record(0x00FC, &string);
    strings.extend(record(0x003C, &[7]).repeat(records as usize));
    let mut all = number(0, 0, 0, 1.0);
    all.extend((1..=cells).flat_map(|row| shared(row, 0, 0)));
    one_sheet(&strings, &all)
}

#[test]
fn stop_ends_the_reading_of_long_phonetics() {
    let bytes = long_phonetics(400_000, 20_000);
    let stop = StopSignal::default();
    let signal = stop.clone();
    let (ended, end) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = ended.send(ours_until(&bytes, &signal));
    });
    std::thread::sleep(Duration::from_secs(3));
    if let Ok(early) = end.try_recv() {
        // Linear work ends long before, and there is nothing left to stop.
        assert_eq!(early.map(|table| table.len()), Ok(20_001));
        return;
    }
    let stopped = Instant::now();
    stop.stop();
    let terminal = end.recv_timeout(Duration::from_secs(10));
    println!("{:?} after Stop", stopped.elapsed());
    assert_eq!(terminal, Ok(Err(Terminal::Stopped)));
    assert!(stopped.elapsed() < Duration::from_secs(1));
}

#[test]
fn the_time_for_shared_strings_grows_only_with_the_file() {
    let book = long_phonetics;
    let time = |bytes: &[u8]| {
        let started = Instant::now();
        let end = ours(bytes).map(|table| table.len());
        (end, started.elapsed())
    };
    // Each part alone, then both in one file.
    let (records, cells) = (time(&book(400_000, 1)), time(&book(1, 20_000)));
    let bytes = book(400_000, 20_000);
    let both = time(&bytes);
    println!(
        "{} bytes: {records:?}, {cells:?}, both {both:?}",
        bytes.len()
    );
    assert!(both.1 < (records.1 + cells.1) * 4 + Duration::from_millis(500));
    assert_eq!(both.0, Ok(20_001));
}
