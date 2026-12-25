//! csv.read in a run: who may read which file, and what one read promises.
#![cfg(any(target_os = "linux", windows))]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/folder.rs"]
mod folder;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use folder::*;
use lensweft_editor::{workflow::decode, workflow::OpenedWorkflow, Id};
use lensweft_runtime::{file_grants::FileGrants, limits::*, runtime_v1::*, ReadError};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::json;
#[cfg(target_os = "linux")]
use std::fs;
use std::{cell::Cell, collections::HashMap, sync::Arc, time::Duration};
use tables::*;

/// One byte more than the largest file for a table.
const TOO_BIG: ReadError = ReadError::OverLimit(Excess {
    what: Quantity::FileBytes,
    found: MAX_TABLE_FILE_BYTES as u64 + 1,
    limit: MAX_TABLE_FILE_BYTES as u64,
});

fn one_read(path: &str) -> Vec<u8> {
    wire(
        &[("out", "DataTable", "output")],
        vec![read("read", path, "out")],
    )
}

fn granted(wire: &[u8], node: &str, requested: &str, picked: &str) -> FileGrants {
    let mut grants = FileGrants::for_run(run_key(wire));
    grants.grant(id(node), requested.into(), pick(picked).unwrap());
    grants
}

fn report(wire: &[u8], files: &dyn FileHost, stop: &StopSignal) -> RunReport {
    Run {
        wire,
        columns: &[],
        files,
        stop,
        inputs: HashMap::new(),
    }
    .report()
}

fn refused(report: &RunReport, path: &str) {
    assert_eq!(
        report.terminal,
        Terminal::Rejected(Failure::File(ReadError::Denied))
    );
    assert_eq!(report.rejected_node, Some(id("read")));
    assert_eq!(report.refused_file.as_deref(), Some(path));
    assert!(report.events.is_empty() && report.outputs.is_empty());
}

#[test]
fn the_file_the_user_confirmed_becomes_the_table() {
    let folder = Folder::new();
    let path = folder.file("Đơn hàng.csv", "tỉnh,số\nHuế,\"1,5\"\n".as_bytes());
    let wire = one_read(&path);
    let report = report(
        &wire,
        &granted(&wire, "read", &path, &path),
        &StopSignal::default(),
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(output(&report, "out"), ["tỉnh|số", "Huế|1,5"]);
}

#[test]
fn a_picked_file_replaces_the_requested_one_for_this_step_only() {
    let folder = Folder::new();
    let asked = folder.file("asked.csv", b"a\nasked\n");
    let picked = folder.file("picked.csv", b"a\npicked\n");
    let wire = one_read(&asked);
    let report = report(
        &wire,
        &granted(&wire, "read", &asked, &picked),
        &StopSignal::default(),
    );
    assert_eq!(output(&report, "out"), ["a", "picked"]);
}

#[test]
fn no_grant_or_another_ones_grant_refuses_before_any_step() {
    let folder = Folder::new();
    let path = folder.file("a.csv", b"a\n1\n");
    let wire = one_read(&path);
    let stop = StopSignal::default();
    refused(&report(&wire, &NoFiles, &stop), &path);
    refused(
        &report(&wire, &granted(&wire, "other", &path, &path), &stop),
        &path,
    );
    refused(
        &report(&wire, &granted(&wire, "read", "/else.csv", &path), &stop),
        &path,
    );
    let mut others = [(); 4].map(|()| run_key(&wire));
    others[0].workflow_id = id("other");
    others[1].revision = 8;
    others[2].revision_hash = [0; 32];
    others[3].generation = 4;
    for other in others {
        let mut grants = FileGrants::for_run(other);
        grants.grant(id("read"), path.clone(), pick(&path).unwrap());
        refused(&report(&wire, &grants, &stop), &path);
    }
}

#[test]
fn an_untaken_branch_still_needs_its_grant_and_is_listed() {
    let path = "/data/untaken.csv";
    let body = vec![json!({"id":"choose","kind":"if",
        "condition":{"kind":"literal","value":{"type":"Boolean","value":false}},
        "then":[read("read", path, "out")],"else":[]})];
    let wire = wire(&[("out", "DataTable", "output")], body);
    let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
        panic!("the test workflow must open")
    };
    assert_eq!(
        file_needs(draft.editor().document()),
        [FileNeed {
            calls: vec![],
            node: id("read"),
            action: "csv.read",
            access: Access::Content {
                limit: MAX_TABLE_FILE_BYTES
            },
            path: NeededPath::Literal(path.into()),
        }]
    );
    refused(&report(&wire, &NoFiles, &StopSignal::default()), path);
}

#[test]
fn a_path_input_is_a_request_that_still_needs_the_grant() {
    let folder = Folder::new();
    let path = folder.file("a.csv", b"a\n1\n");
    let mut step = read("read", "x", "out");
    step["inputs"]["path"] = from("source");
    let wire = wire(
        &[
            ("source", "FilePath", "input"),
            ("out", "DataTable", "output"),
        ],
        vec![step],
    );
    let inputs = || HashMap::from([(id("source"), Value::FilePath(path.clone()))]);
    let run = |files: &dyn FileHost, inputs: HashMap<Id, Value>| {
        Run {
            wire: &wire,
            columns: &[],
            files,
            stop: &StopSignal::default(),
            inputs,
        }
        .report()
    };
    refused(&run(&NoFiles, inputs()), &path);
    let report = run(&granted(&wire, "read", &path, &path), inputs());
    assert_eq!(output(&report, "out"), ["a", "1"]);
}

/// Acts on the n-th check of a read, which is where another program could.
struct Between<'a> {
    inner: &'a FileGrants,
    at: usize,
    seen: Cell<usize>,
    act: &'a dyn Fn(),
}

impl FileHost for Between<'_> {
    fn grants(&self, run: &RunKey, claim: FileClaim<'_>) -> bool {
        self.inner.grants(run, claim)
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        self.inner.content(read, limit, &|| {
            self.seen.set(self.seen.get() + 1);
            if self.seen.get() == self.at {
                (self.act)();
            }
            check()
        })
    }
}

#[test]
fn stop_at_any_point_of_a_read_ends_the_run_without_a_table() {
    let folder = Folder::new();
    let path = folder.file("a.csv", format!("a\n{}\n", "x".repeat(600)).as_bytes());
    let wire = one_read(&path);
    let mut stopped = 0;
    for at in 1.. {
        let stop = StopSignal::default();
        let grants = granted(&wire, "read", &path, &path);
        let files = Between {
            inner: &grants,
            at,
            seen: Cell::new(0),
            act: &|| stop.stop(),
        };
        let report = report(&wire, &files, &stop);
        if files.seen.get() < at {
            assert_eq!(report.terminal, Terminal::Succeeded);
            break;
        }
        stopped += 1;
        assert_eq!(report.terminal, Terminal::Stopped);
        assert!(report.outputs.is_empty());
    }
    assert!(stopped > 6, "the read has too few checks: {stopped}");
}

// Windows lets nobody write to the file while its content is open.
#[cfg(target_os = "linux")]
#[test]
fn a_file_that_changes_during_a_read_is_named_and_never_mixed() {
    let old = format!("a\n{}\n", "x".repeat(600));
    let new = format!("a\n{}\n", "y".repeat(600));
    let mut changed = 0;
    for at in 1.. {
        let folder = Folder::new();
        let path = folder.file("a.csv", old.as_bytes());
        let wire = one_read(&path);
        let grants = granted(&wire, "read", &path, &path);
        let files = Between {
            inner: &grants,
            at,
            seen: Cell::new(0),
            act: &|| {
                // Same length, so only identity and content can tell.
                std::thread::sleep(std::time::Duration::from_millis(5));
                fs::write(&path, &new).unwrap()
            },
        };
        let report = report(&wire, &files, &StopSignal::default());
        if files.seen.get() < at {
            break;
        }
        if report.terminal == Terminal::Succeeded {
            assert_eq!(
                output(&report, "out"),
                old.trim_end().split('\n').collect::<Vec<_>>()
            );
            continue;
        }
        changed += 1;
        assert_eq!(
            report.terminal,
            Terminal::Failed(Failure::File(ReadError::Changed))
        );
        assert_eq!(report.rejected_node, Some(id("read")));
        assert_eq!(report.refused_file.as_deref(), Some(path.as_str()));
        assert!(report.outputs.is_empty());
    }
    assert!(changed > 6, "too few changes were noticed: {changed}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_replaced_after_the_choice_is_not_read() {
    let folder = Folder::new();
    let path = folder.file("a.csv", b"a\n1\n");
    let wire = one_read(&path);
    let grants = granted(&wire, "read", &path, &path);
    let other = folder.file("b.csv", b"a\n2\n");
    fs::rename(other, &path).unwrap();
    let report = report(&wire, &grants, &StopSignal::default());
    assert!(matches!(
        report.terminal,
        Terminal::Failed(Failure::File(
            ReadError::Changed | ReadError::UnverifiedPath
        ))
    ));
    assert!(report.outputs.is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn a_link_cannot_be_granted() {
    let folder = Folder::new();
    let path = folder.file("a.csv", b"a\n1\n");
    pick(&path).unwrap();
    let link = folder.root.join("link.csv");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert_eq!(pick(&plain(&link)).err(), Some(ReadError::UnverifiedPath));
    fs::remove_file(&link).unwrap();
    fs::hard_link(&path, &link).unwrap();
    assert_eq!(pick(&plain(&link)).err(), Some(ReadError::UnverifiedPath));
}

#[cfg(target_os = "linux")]
#[test]
fn two_steps_can_share_one_choice_and_both_notice_a_change() {
    let folder = Folder::new();
    let path = folder.file("a.csv", b"a\n1\n");
    let wire = wire(
        &[
            ("one", "DataTable", "output"),
            ("two", "DataTable", "output"),
        ],
        vec![read("first", &path, "one"), read("read", &path, "two")],
    );
    let grants = || {
        let file = pick(&path).unwrap();
        let mut grants = FileGrants::for_run(run_key(&wire));
        grants.grant(id("first"), path.clone(), file.share().unwrap());
        grants.grant(id("read"), path.clone(), file);
        grants
    };
    let both = report(&wire, &grants(), &StopSignal::default());
    assert_eq!(output(&both, "one"), ["a", "1"]);
    assert_eq!(output(&both, "two"), ["a", "1"]);

    let stale = grants();
    std::thread::sleep(std::time::Duration::from_millis(12));
    fs::write(&path, b"a\n2\n").unwrap();
    let changed = report(&wire, &stale, &StopSignal::default());
    assert_eq!(
        changed.terminal,
        Terminal::Failed(Failure::File(ReadError::Changed))
    );
    assert_eq!(changed.rejected_node, Some(id("first")));
}

#[test]
fn size_encoding_and_shape_problems_name_the_step_and_the_file_only() {
    let folder = Folder::new();
    let big = folder.file("big.csv", &vec![b'x'; MAX_TABLE_FILE_BYTES + 1]);
    assert_eq!(pick(&big).err(), Some(TOO_BIG));
    for (bytes, expected) in [
        (&b"a\n\xff\n"[..], ReadError::InvalidEncoding { byte: 2 }),
        (
            b"a,b\nprivate\n",
            ReadError::CsvRow {
                line: 2,
                cells: 1,
                expected: 2,
            },
        ),
        (b"", ReadError::InvalidCsv),
    ] {
        let path = folder.file("bad.csv", bytes);
        let wire = one_read(&path);
        let grants = granted(&wire, "read", &path, &path);
        let report = report(&wire, &grants, &StopSignal::default());
        assert_eq!(report.terminal, Terminal::Failed(Failure::File(expected)));
        assert_eq!(report.rejected_node, Some(id("read")));
        assert_eq!(report.refused_file.as_deref(), Some(path.as_str()));
    }
}

/// The names a chosen file offers for the table `out`.
fn header(wire: &[u8], path: &str) -> Result<Vec<String>, ReadError> {
    let Ok(OpenedWorkflow::Editable(draft)) = decode(wire) else {
        panic!("editable fixture");
    };
    let header = table_header(draft.editor().document(), &id("out")).expect("one read step");
    header.read(
        path.into(),
        Arc::new(StopSignal::default().control()),
        Deadline::after(Duration::from_secs(20)).unwrap(),
    )
}

#[test]
fn a_chosen_file_offers_the_names_that_a_run_would_find() {
    let folder = Folder::new();
    // The workflow asks for a file that is not there. Only the choice counts.
    let csv = one_read("/lensweft-missing/orders.csv");
    let good = folder.file("đơn.csv", "tỉnh,\"số, lẻ\"\nHuế,1\n".as_bytes());
    assert_eq!(header(&csv, &good).unwrap(), ["tỉnh", "số, lẻ"]);
    for (bytes, expected) in [
        (&b"a,a\n1,2\n"[..], ReadError::CsvColumnName { column: 2 }),
        (
            b"a,b\nprivate\n",
            ReadError::CsvRow {
                line: 2,
                cells: 1,
                expected: 2,
            },
        ),
        (b"a\n\xff\n", ReadError::InvalidEncoding { byte: 2 }),
        (&vec![b'x'; MAX_TABLE_FILE_BYTES + 1], TOO_BIG),
    ] {
        assert_eq!(header(&csv, &folder.file("bad.csv", bytes)), Err(expected));
    }
    assert_eq!(
        header(&csv, &folder.path("missing.csv")),
        Err(ReadError::UnverifiedPath)
    );

    let cell =
        |at: &str, text: &str| format!(r#"<c r="{at}" t="inlineStr"><is><t>{text}</t></is></c>"#);
    let rows = format!(
        r#"<row r="1">{}{}</row><row r="2">{}{}</row>"#,
        cell("A1", "Region"),
        cell("B1", "Item"),
        cell("A2", "North"),
        cell("B2", "Tea")
    );
    let book = folder.file("orders.xlsx", &workbook::xlsx(&[("Data", &rows)], &[]));
    let sheet = |name: &str| {
        let input = literal("FilePath", json!("/lensweft-missing/orders.xlsx"));
        let mut step = read_from("read", "excel.read_file", input, "out");
        step["inputs"]["sheet"] = literal("Text", json!(name));
        wire(&[("out", "DataTable", "output")], vec![step])
    };
    assert_eq!(header(&sheet("Data"), &book).unwrap(), ["Region", "Item"]);
    assert_eq!(header(&sheet("data"), &book), Err(ReadError::MissingSheet));
    assert_eq!(
        header(&sheet("Data"), &good),
        Err(ReadError::InvalidWorkbook)
    );
}

#[test]
fn only_a_table_that_one_step_reads_from_a_file_has_a_header() {
    let table = |steps: Vec<serde_json::Value>| {
        let wire = wire(&[("out", "DataTable", "output")], steps);
        let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
            panic!("editable fixture");
        };
        let document = draft.editor().document();
        let header = table_header(document, &id("out"));
        let path = table_path(document, &id("out"));
        assert_eq!(path, header.as_ref().map(|_| "/a.csv"));
        header
    };
    assert!(table(vec![read("one", "/a.csv", "out")]).is_some());
    assert_eq!(table(vec![]), None);
    let two = vec![read("one", "/a.csv", "out"), read("two", "/b.csv", "out")];
    assert_eq!(table(two), None);
    let mut other = read("one", "/a.csv", "out");
    other["inputs"]["delimiter"] = literal("Text", json!(":"));
    assert_eq!(table(vec![other]), None);
}

#[test]
fn other_encodings_and_delimiters_are_refused_by_name() {
    for (field, value) in [("encoding", "ascii"), ("delimiter", ":")] {
        let mut step = read("read", "/a.csv", "out");
        step["inputs"][field] = literal("Text", json!(value));
        let wire = wire(&[("out", "DataTable", "output")], vec![step]);
        let report = report(&wire, &NoFiles, &StopSignal::default());
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::UnsupportedOption(field))
        );
        assert_eq!(report.rejected_node, Some(id("read")));
    }
}

#[test]
fn read_filter_sort_group_is_one_run() {
    let folder = Folder::new();
    let path = folder.file(
        "orders.csv",
        b"city,state\nHue,paid\nVinh,open\nDa Nang,paid\nHue,paid\n",
    );
    let wire = wire(
        &[
            ("raw", "DataTable", "local"),
            ("paid", "DataTable", "local"),
            ("sorted", "DataTable", "local"),
            ("out", "DataTable", "output"),
        ],
        vec![
            read("read", &path, "raw"),
            filter("filter", "raw", &[("state", "eq", "paid")], "paid"),
            sort("sort", "paid", &[("city", "asc")], "sorted"),
            group("group", "sorted", &["city"], "orders", "out"),
        ],
    );
    let columns: Vec<_> = [("raw", "state"), ("paid", "city"), ("sorted", "city")]
        .map(|(table, name)| (column(table, name), name.to_owned()))
        .into();
    let report = Run {
        wire: &wire,
        columns: &columns,
        files: &granted(&wire, "read", &path, &path),
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(
        output(&report, "out"),
        ["city|orders", "Da Nang|1", "Hue|2"]
    );
}
