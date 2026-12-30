use super::*;
use lensweft_editor::Id;
use lensweft_runtime::{
    ReadError,
    runtime_v1::{
        FileClaim, FileHost, FileRead, Host, ReadCheck, Request, RunKey, Terminal, run_with,
    },
};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::json;
use std::time::Duration;

struct Memory<'a>(&'a [u8]);

impl FileHost for Memory<'_> {
    fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
        claim.path == Some("fixture.csv")
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        check()?;
        assert_eq!(read.path, "fixture.csv");
        assert!(self.0.len() <= limit);
        Ok(self.0.to_vec())
    }
}

/// Read through the shipped Runtime V1 CSV entry point, with synthetic bytes as the file.
pub(in crate::studio) fn read_report(
    bytes: &[u8],
    after: Vec<serde_json::Value>,
) -> lensweft_runtime::runtime_v1::RunReport {
    let mut body = vec![
        json!({"id":"reader","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"fixture.csv"}}},
        "outputs":{"table":"table"}}),
    ];
    body.extend(after);
    let wire = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"export","name":"Export","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"table","name":"Table","type":"DataTable","scope":"output"}],
        "body":body
    }))
    .unwrap();
    run_fixture(bytes, &wire)
}

pub(in crate::studio) fn run_fixture(
    bytes: &[u8],
    wire: &[u8],
) -> lensweft_runtime::runtime_v1::RunReport {
    run_with(
        Request {
            workflow: wire,
            workflow_id: &Id::new("export").unwrap(),
            revision: 1,
            revision_hash: Sha256::digest(wire).into(),
            generation: 1,
            inputs: &Default::default(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
        },
        Host {
            files: &Memory(bytes),
            ..Host::default()
        },
        &|_| {},
    )
}

pub(in crate::studio) fn read_table(bytes: &[u8]) -> DataTable {
    let mut report = read_report(bytes, vec![]);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let (_, Value::Table(table)) = report.outputs.pop().unwrap() else {
        panic!("table output")
    };
    table
}

fn encode_source(fields: &[Vec<String>]) -> Vec<u8> {
    // Independent spelling of the source: quote every field and use LF records.
    fields
        .iter()
        .map(|row| {
            let mut result = row
                .iter()
                .map(|cell| format!("\"{}\"", cell.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(",");
            result.push('\n');
            result
        })
        .collect::<String>()
        .into_bytes()
}

#[test]
fn csv_round_trip_through_runtime_reader_for_generated_hostile_tables() {
    let long = "\"🧵\r\n\0".repeat(4097);
    let atoms = [
        "",
        "0007",
        "Đỗ",
        "\"",
        "`",
        ",",
        "\n",
        "\r",
        "\r\n",
        "\0",
        "\u{feff}",
        "\u{202e}يمين🧵",
        "=1+2",
        "+7",
        "-7",
        "@one",
        "\tall",
        "\rtest",
        &long,
    ];
    let mut state = 0xabcdef_u32;
    for shape in 0..96 {
        let width = 1 + shape % 7;
        let mut fields = vec![(0..width).map(|col| format!("@header_{col}")).collect()];
        for row in 0..shape % 12 {
            fields.push(
                (0..width)
                    .map(|column| {
                        if row + column == 0 {
                            return String::new();
                        }
                        let mut cell = String::new();
                        for _ in 0..(row + column) % 8 {
                            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            cell.push_str(atoms[(state >> 8) as usize % atoms.len()]);
                        }
                        cell
                    })
                    .collect(),
            );
        }
        let source = read_table(&encode_source(&fields));
        let mut written = Vec::new();
        let formulas = write_csv(
            &source,
            Delimiter::Comma,
            &mut written,
            &Cancellation::default(),
        )
        .unwrap();
        assert!(written.starts_with(b"\xef\xbb\xbf"));
        assert!(written.ends_with(b"\r\n"));
        assert_eq!(
            formulas,
            fields
                .iter()
                .flatten()
                .filter(|field| {
                    // A signed number is not a formula; anything after it is.
                    let number = |rest: &str| {
                        rest.contains(|c: char| c.is_ascii_digit())
                            && rest.trim_matches(|c| "0123456789.,".contains(c)).is_empty()
                    };
                    match field.as_bytes().first() {
                        Some(b'=' | b'@' | b'\t' | b'\r') => true,
                        Some(b'+' | b'-') => !number(&field[1..]),
                        _ => false,
                    }
                })
                .count()
        );
        let readback = read_table(&written);
        assert_eq!(
            readback.columns().map(|col| col.name).collect::<Vec<_>>(),
            fields[0]
        );
        assert_eq!(
            readback
                .rows()
                .iter()
                .map(|row| row.cells())
                .collect::<Vec<_>>(),
            fields[1..]
        );
    }
}

#[test]
fn exact_csv_and_page_clipboard_limit() {
    let table = read_table(b"a,b,c\n\"\",0007,\"quotes\"\"\r\n\0\"\n=1+2,\"a\tb\",c\n");
    let mut out = Vec::new();
    assert_eq!(
        write_csv(&table, Delimiter::Comma, &mut out, &Cancellation::default()).unwrap(),
        1
    );
    assert_eq!(
        out,
        b"\xef\xbb\xbfa,b,c\r\n\"\",0007,\"quotes\"\"\r\n\0\"\r\n=1+2,a\tb,c\r\n"
    );
    // The sign in the first row cannot be on the clipboard.
    assert_eq!(
        copy_text(&table).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    let table = read_table(b"a,b\n0007,x\n=1+2,\"a\tb\"\n");
    assert_eq!(
        copy_text(&table).unwrap(),
        ("a\tb\r\n0007\tx\r\n=1+2\t\"a\tb\"\r\n".into(), 1)
    );

    for size in [COPY_LIMIT - 5, COPY_LIMIT - 4, COPY_LIMIT + 1] {
        let table = read_table(format!("h\n{}\n", "a".repeat(size)).as_bytes());
        let copied = copy_text(&table);
        if size == COPY_LIMIT - 5 {
            assert_eq!(copied.unwrap().0.len(), COPY_LIMIT);
        } else {
            assert_eq!(copied.unwrap_err().kind(), io::ErrorKind::FileTooLarge);
        }
    }
}

#[test]
fn staged_save_replaces_only_the_confirmed_file_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Cà phê.csv");
    let table = read_table(b"h\nx\n");

    let cancel = Cancellation::default();
    let vacant = Destination::inspect(path.clone(), &cancel).unwrap();
    fs::write(&path, b"existing").unwrap();
    assert!(matches!(
        save(&table, Delimiter::Comma, &vacant, &cancel),
        Err(SaveError::Conflict)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"existing");

    let cancel = Cancellation::default();
    let occupied = Destination::inspect(path.clone(), &cancel).unwrap();
    fs::write(&path, b"changed").unwrap();
    assert!(matches!(
        save(&table, Delimiter::Comma, &occupied, &cancel),
        Err(SaveError::Conflict)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"changed");

    let cancel = Cancellation::default();
    let occupied = Destination::inspect(path.clone(), &cancel).unwrap();
    assert_eq!(
        save(&table, Delimiter::Comma, &occupied, &cancel)
            .unwrap()
            .formulas,
        0
    );
    assert_eq!(fs::read(&path).unwrap(), b"\xef\xbb\xbfh\r\nx\r\n");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn cancelled_or_failed_stages_leave_existing_file_and_clean_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("existing.csv");
    fs::write(&path, b"keep").unwrap();
    let table = read_table(b"h\nx\n");

    struct Fault<'a> {
        file: &'a mut File,
        flush_fails: bool,
    }
    impl Write for Fault<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.flush_fails {
                self.file.write(bytes)
            } else {
                Err(io::Error::from(io::ErrorKind::StorageFull))
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("injected flush failure"))
        }
    }
    for flush_fails in [false, true] {
        let cancel = Cancellation::default();
        let dest = Destination::inspect(path.clone(), &cancel).unwrap();
        let result = save_with(
            &dest,
            &cancel,
            |file| {
                write_csv(
                    &table,
                    Delimiter::Comma,
                    Fault { file, flush_fails },
                    &cancel,
                )
            },
            |_, _, _| panic!("publish after broken stage"),
        );
        assert!(matches!(result, Err(SaveError::Io(_))));
        assert_eq!(fs::read(&path).unwrap(), b"keep");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    struct CancelAfterWrite<'a>(&'a mut File, &'a Cancellation);
    impl Write for CancelAfterWrite<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let size = self.0.write(bytes)?;
            assert!(self.1.transition(CANCELLED));
            Ok(size)
        }

        fn flush(&mut self) -> io::Result<()> {
            panic!("flush after cancellation")
        }
    }
    let cancel = Cancellation::default();
    let dest = Destination::inspect(path.clone(), &cancel).unwrap();
    let result = save_with(
        &dest,
        &cancel,
        |file| {
            write_csv(
                &table,
                Delimiter::Comma,
                CancelAfterWrite(file, &cancel),
                &cancel,
            )
        },
        |_, _, _| panic!("publish after partial write"),
    );
    assert!(
        matches!(result, Err(SaveError::Io(error)) if error.kind() == io::ErrorKind::Interrupted)
    );
    assert_eq!(fs::read(&path).unwrap(), b"keep");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

    let cancel = Cancellation::default();
    let dest = Destination::inspect(path.clone(), &cancel).unwrap();
    let result = save_with(
        &dest,
        &cancel,
        |file| {
            let result = write_csv(&table, Delimiter::Comma, file, &cancel);
            assert!(cancel.transition(CANCELLED));
            result
        },
        |_, _, _| panic!("publish after cancel"),
    );
    assert!(matches!(
        result,
        Err(SaveError::Cancelled | SaveError::Io(_))
    ));
    assert_eq!(fs::read(&path).unwrap(), b"keep");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

    let cancel = Cancellation::default();
    let dest = Destination::inspect(path.clone(), &cancel).unwrap();
    let result = save_with(
        &dest,
        &cancel,
        |file| write_csv(&table, Delimiter::Comma, file, &cancel),
        |_, _, _| {
            Err(PublicationError::BeforePublication(io::Error::other(
                "injected rename failure",
            )))
        },
    );
    assert!(matches!(result, Err(SaveError::Io(_))));
    assert_eq!(fs::read(&path).unwrap(), b"keep");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

    let cancel = Cancellation::default();
    let parent = dir.path().join("gone");
    fs::create_dir(&parent).unwrap();
    let dest = Destination::inspect(parent.join("file.csv"), &cancel).unwrap();
    fs::remove_dir(&parent).unwrap();
    let result = save_with(
        &dest,
        &cancel,
        |_| panic!("write after create failure"),
        publish,
    );
    assert!(matches!(result, Err(SaveError::Io(error)) if error.kind() == io::ErrorKind::NotFound));
}

#[test]
fn uncertain_durability_reports_the_visible_path_and_formula_count() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("visible.csv");
    let cancel = Cancellation::default();
    let table = read_table(b"h\n=1+2\n");
    let dest = Destination::inspect(path.clone(), &cancel).unwrap();
    let result = save_with(
        &dest,
        &cancel,
        |file| write_csv(&table, Delimiter::Comma, file, &cancel),
        |file, path, mode| {
            publish(file, path, mode)?;
            Err(PublicationError::VisibleDurabilityUncertain(
                io::Error::other("injected lost acknowledgement"),
            ))
        },
    );
    assert!(
        matches!(result, Err(SaveError::Uncertain { path: visible, stats: ExportStats { formulas: 1, .. }, .. }) if visible == path)
    );
    assert!(!cancel.transition(CANCELLED));
    assert_eq!(fs::read(path).unwrap(), b"\xef\xbb\xbfh\r\n=1+2\r\n");
}

#[test]
fn csv_streams_a_two_million_cell_table_through_a_small_buffer() {
    let columns = 200;
    let rows = lensweft_runtime::limits::MAX_TABLE_CELLS / columns - 1;
    let mut source = (0..columns)
        .map(|col| format!("column_{col}"))
        .collect::<Vec<_>>()
        .join(",");
    source.push('\n');
    for _ in 0..rows - 1 {
        source.push_str(&"x,".repeat(columns - 1));
        source.push_str("z\n");
    }
    source.push_str(&"x,".repeat(columns - 1));
    source.push_str("=1+2\n");
    let table = read_table(source.as_bytes());
    drop(source);
    assert_eq!(table.rows().len(), rows);

    #[derive(Default)]
    struct SmallWrites(usize);
    impl Write for SmallWrites {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            assert!(bytes.len() <= 4096);
            self.0 += bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut out = SmallWrites::default();
    let formulas = write_csv(
        &table,
        Delimiter::Comma,
        BufWriter::with_capacity(4096, &mut out),
        &Cancellation::default(),
    )
    .unwrap();
    assert!(out.0 > 4_000_000);
    assert_eq!(formulas, 1);
}

include!("review10_export_test.rs");

#[test]
fn the_chosen_sign_stands_between_the_values() {
    use crate::studio::choices::Separator;
    let table = read_table(b"a,b\n\"1,5\",x;y\n");
    let written = Separator::ALL.map(|one| {
        let mut out = Vec::new();
        write_csv(&table, one.delimiter(), &mut out, &Cancellation::default()).unwrap();
        String::from_utf8(out).unwrap().replace('\u{feff}', "")
    });
    assert_eq!(
        written,
        [
            "a,b\r\n\"1,5\",x;y\r\n",
            "a;b\r\n1,5;\"x;y\"\r\n",
            "a\tb\r\n1,5\tx;y\r\n"
        ]
    );
}
