//! File readers in a run, including paths that the run computes. Each reads
//! only what the user granted.
#![cfg(any(target_os = "linux", windows))]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/folder.rs"]
mod folder;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/old_workbook.rs"]
mod old_workbook;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/workbook.rs"]
mod workbook;

use folder::*;
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow},
    Id, PriorTextTarget,
};
use lensweft_runtime::{file_grants::FileGrants, limits::*, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use sha2::Digest;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
};
use tables::*;

const FILE_STEPS: [(&str, &str); 3] = [
    ("file.read_text", "Text"),
    ("file.info", "Record"),
    ("file.exists", "Boolean"),
];

fn one(action: &str, path: &str) -> Vec<u8> {
    let (kind, input) = if action == "file.list" {
        ("List", literal("FolderPath", json!(path)))
    } else {
        let kind = match action {
            "excel.read_file" => "DataTable",
            "file.checksum" => "Text",
            _ => FILE_STEPS.iter().find(|(id, _)| *id == action).unwrap().1,
        };
        (kind, literal("FilePath", json!(path)))
    };
    wire(
        &[("out", kind, "output")],
        vec![read_from("read", action, input, "out")],
    )
}

fn run(wire: &[u8], files: &dyn FileHost, stop: &StopSignal) -> RunReport {
    Run {
        wire,
        columns: &[],
        files,
        stop,
        inputs: HashMap::new(),
    }
    .report()
}

/// What the user grants when they accept exactly what the step asks for.
fn accept(wire: &[u8], action: &str, path: &str) -> FileGrants {
    let mut grants = FileGrants::for_run(run_key(wire));
    let node = id("read");
    match action {
        "file.exists" => {
            let (folder, name) = pick_parent(path).unwrap();
            grants.grant_presence(node, path.into(), folder, name);
        }
        "file.list" => grants.grant_listing(node, path.into(), pick_folder(path).unwrap()),
        _ => grants.grant(node, path.into(), pick_any_size(path)),
    }
    grants
}

fn accepted(action: &str, path: &str) -> RunReport {
    let wire = one(action, path);
    run(&wire, &accept(&wire, action, path), &StopSignal::default())
}

#[test]
fn a_path_produced_by_copy_is_an_authorable_computed_read() {
    let source = literal("FilePath", json!(r"C:\data\source.txt"));
    let destination = literal("FilePath", json!(r"C:\data\copy.txt"));
    let copy = step(
        "copy",
        "file.copy",
        json!({"source": source, "destination": destination,
            "collision": literal("Text", json!("fail"))}),
        json!({"file": "copied"}),
    );
    let read = read_from("read", "file.read_text", from("copied"), "out");
    let declared = [("copied", "FilePath", "local"), ("out", "Text", "output")];
    let raw = wire(&declared, vec![copy.clone(), read.clone()]);
    let mut bytes =
        serde_json::to_vec_pretty(&serde_json::from_slice::<Json>(&raw).unwrap()).unwrap();
    bytes.push(b'\n');
    let Ok(OpenedWorkflow::Editable(draft)) = decode(&bytes) else {
        panic!("the read must accept the earlier FilePath result");
    };
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    let document = draft.editor().document();
    let entry = lensweft_catalog::resolve("file.read_text", Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(descriptor) = &entry.kind else {
        panic!("expected a file reader");
    };
    let path = descriptor
        .fields
        .iter()
        .find(|field| field.key == "path")
        .unwrap();
    assert_eq!(
        draft.editor().prior_produced_text_sources(
            PriorTextTarget::Saved {
                workflow: document.id(),
                revision: document.revision(),
                node: &id("read"),
            },
            entry.id,
            descriptor.version,
            path,
            None,
        ),
        Ok(vec![&id("copied")])
    );
    assert_eq!(
        file_needs(document)[0].path,
        NeededPath::Computed(id("copied"))
    );
    let findings = check(document, &[], true);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].node, Some(id("copy")));
    assert_eq!(findings[0].failure, Failure::UnsupportedAction);

    let too_early = wire(&declared, vec![read, copy]);
    assert!(!matches!(
        decode(&too_early),
        Ok(OpenedWorkflow::Editable(_))
    ));
}

#[test]
fn a_computed_path_can_feed_checksum_with_a_folder_grant() {
    let folder = Folder::new();
    folder.file("a.bin", b"\xff\0");
    let root = plain(&folder.root);
    let checksum = read_from("read", "file.checksum", from("file"), "digest");
    let wire = wire(
        &[
            ("files", "List", "local"),
            ("file", "Text", "local"),
            ("digest", "Text", "output"),
        ],
        vec![
            read_from(
                "list",
                "file.list",
                literal("FolderPath", json!(root)),
                "files",
            ),
            each("loop", "files", "file", vec![checksum]),
        ],
    );
    let picked = pick_folder(&root).unwrap();
    let mut grants = FileGrants::for_run(run_key(&wire));
    grants.grant_listing(id("list"), root, picked.share());
    let stop = StopSignal::default();
    let denied = run(&wire, &grants, &stop);
    assert_eq!(
        denied.terminal,
        Terminal::Rejected(Failure::File(ReadError::Denied))
    );
    assert!(denied.events.is_empty());

    grants.grant_inside(id("read"), picked);
    let report = run(&wire, &grants, &stop);
    let expected = format!("{:x}", sha2::Sha256::digest(b"\xff\0"));
    assert!(matches!(value(&report), Value::Text(digest) if digest == &expected));
}

#[test]
fn checksum_keeps_the_existing_file_size_limit() {
    let folder = Folder::new();
    let limit = lensweft_runtime::MAX_BYTES;
    let bytes = vec![0xff; limit];
    let full = folder.file("full.bin", &bytes);
    let expected = format!("{:x}", sha2::Sha256::digest(&bytes));
    assert!(
        matches!(value(&accepted("file.checksum", &full)), Value::Text(digest) if digest == &expected)
    );
    let too_large = folder.file("too-large.bin", &vec![0xff; limit + 1]);
    failed(
        &accepted("file.checksum", &too_large),
        too_big(limit),
        &too_large,
    );
}

#[test]
fn file_info_record_can_feed_a_text_template() {
    let folder = Folder::new();
    let path = folder.file("note.txt", b"text");
    let info = read_from(
        "read",
        "file.info",
        literal("FilePath", json!(path)),
        "info",
    );
    let format = step(
        "format",
        "text.format",
        json!({"template": literal("Text", json!("File: {name}")), "values": from("info")}),
        json!({"text": "out"}),
    );
    let wire = wire(
        &[("info", "Record", "local"), ("out", "Text", "output")],
        vec![info, format],
    );
    let report = run(
        &wire,
        &accept(&wire, "file.info", &path),
        &StopSignal::default(),
    );
    assert!(matches!(value(&report), Value::Text(text) if text == "File: note.txt"));
}

fn value(report: &RunReport) -> &Value {
    assert_eq!(report.terminal, Terminal::Succeeded);
    &report.outputs[0].1
}

fn failed(report: &RunReport, error: ReadError, path: &str) {
    assert_eq!(report.terminal, Terminal::Failed(Failure::File(error)));
    assert_eq!(report.rejected_node, Some(id("read")));
    assert_eq!(report.refused_file.as_deref(), Some(path));
    assert!(report.outputs.is_empty());
}

fn names(report: &RunReport) -> Vec<String> {
    let Value::ListText(paths) = value(report) else {
        panic!("a list of paths")
    };
    paths
        .iter()
        .map(|path| path.rsplit(['/', '\\']).next().unwrap().to_owned())
        .collect()
}

/// The refusal of a file with one byte more than `limit`.
fn too_big(limit: usize) -> ReadError {
    let limit = limit as u64;
    ReadError::OverLimit(Excess {
        what: Quantity::FileBytes,
        found: limit + 1,
        limit,
    })
}

#[test]
fn read_text_returns_the_exact_text_or_a_named_refusal() {
    let folder = Folder::new();
    let original = "\u{feff}dòng 1\r\n\u{feff}dòng 2\0";
    let path = folder.file("Ghi chú.txt", original.as_bytes());
    let report = accepted("file.read_text", &path);
    assert!(matches!(value(&report), Value::Text(text) if text == original));
    let path = folder.file("Unicode.txt", b"\xfe\xff\x00\x41\x00\x0d\x00\x0a");
    let mut step = read_from(
        "read",
        "file.read_text",
        literal("FilePath", json!(path)),
        "out",
    );
    step["inputs"]["encoding"] = literal("Text", json!("utf-16"));
    let wire = wire(&[("out", "Text", "output")], vec![step]);
    let report = run(
        &wire,
        &accept(&wire, "file.read_text", &path),
        &StopSignal::default(),
    );
    assert!(matches!(value(&report), Value::Text(text) if text == "A\r\n"));
    let path = folder.file("full.txt", &vec![b'x'; MAX_TEXT_FILE_BYTES]);
    assert!(matches!(value(&accepted("file.read_text", &path)),
        Value::Text(text) if text.len() == MAX_TEXT_FILE_BYTES));
    for (bytes, error) in [
        (
            vec![b'x'; MAX_TEXT_FILE_BYTES + 1],
            too_big(MAX_TEXT_FILE_BYTES),
        ),
        (
            b"private \xff".to_vec(),
            ReadError::InvalidEncoding { byte: 8 },
        ),
    ] {
        let path = folder.file("bad.txt", &bytes);
        failed(&accepted("file.read_text", &path), error, &path);
    }
}

#[test]
fn info_reports_name_size_time_and_path_of_a_file_of_any_size() {
    let folder = Folder::new();
    let path = folder.file("Báo cáo.bin", &vec![0xff; 12_288]);
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_766_477_109);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let report = accepted("file.info", &path);
    let Value::Record(facts) = value(&report) else {
        panic!("a record")
    };
    let shown: Vec<_> = facts
        .iter()
        .map(|(key, value)| match value {
            Value::Text(text) | Value::FilePath(text) => format!("{key}={text}"),
            Value::Integer(number) => format!("{key}={number}"),
            _ => panic!("{key}"),
        })
        .collect();
    assert_eq!(
        shown,
        [
            "name=Báo cáo.bin".to_owned(),
            format!("size_bytes={}", 12_288),
            "modified_utc=2025-12-23T08:05:09Z".to_owned(),
            format!("path={path}"),
        ]
    );
}

#[test]
fn exists_answers_only_for_the_granted_name() {
    let folder = Folder::new();
    let here = folder.file("here.txt", b"");
    let missing = folder.path("missing.txt");
    assert!(matches!(
        value(&accepted("file.exists", &here)),
        Value::Boolean(true)
    ));
    assert!(matches!(
        value(&accepted("file.exists", &missing)),
        Value::Boolean(false)
    ));
    // The answer is about the moment of the step, not of the grant.
    let wire = one("file.exists", &missing);
    let grants = accept(&wire, "file.exists", &missing);
    folder.file("missing.txt", b"");
    let report = run(&wire, &grants, &StopSignal::default());
    assert!(matches!(value(&report), Value::Boolean(true)));
    // A folder is neither the file nor its absence.
    let nested = folder.folder("nested");
    failed(
        &accepted("file.exists", &nested),
        ReadError::UnverifiedPath,
        &nested,
    );
    // Without its folder, there is nothing to grant.
    assert_eq!(
        pick_parent(&folder.path("gone/file.txt")).err(),
        Some(ReadError::UnverifiedPath)
    );
}

#[test]
fn list_returns_the_files_directly_in_the_folder_in_order() {
    let folder = Folder::new();
    for name in ["b.CSV", "a.csv", "notes.txt", "Đơn.csv"] {
        folder.file(name, b"");
    }
    folder.folder("sub.csv");
    folder.file("sub.csv/inside.csv", b"");
    let path = plain(&folder.root);
    let all = accepted("file.list", &path);
    assert_eq!(names(&all), ["a.csv", "b.CSV", "notes.txt", "Đơn.csv"]);
    let Value::ListText(paths) = value(&all) else {
        unreachable!()
    };
    assert_eq!(paths[0], folder.path("a.csv"));

    let filtered = |pattern: Json| {
        let mut step = read_from(
            "read",
            "file.list",
            literal("FolderPath", json!(path)),
            "out",
        );
        step["inputs"]["pattern"] = pattern;
        let wire = wire(
            &[("out", "List", "output"), ("ask", "Text", "input")],
            vec![step],
        );
        run(
            &wire,
            &accept(&wire, "file.list", &path),
            &StopSignal::default(),
        )
    };
    let named = filtered(literal("Text", json!("*.csv")));
    assert_eq!(names(&named), ["a.csv", "b.CSV", "Đơn.csv"]);
    assert!(names(&filtered(literal("Text", json!("?.md")))).is_empty());
    for refused in [
        literal("Text", json!("")),
        literal("Text", json!("../*")),
        literal("Text", json!("sub\\*")),
        from("ask"),
    ] {
        assert_eq!(
            filtered(refused).terminal,
            Terminal::Rejected(Failure::UnsupportedOption("pattern"))
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_name_that_is_not_text_refuses_the_list_by_its_own_reason() {
    use std::os::unix::ffi::OsStrExt;
    let folder = Folder::new();
    folder.file("good.txt", b"");
    std::fs::write(
        folder.root.join(std::ffi::OsStr::from_bytes(b"\xff.txt")),
        "",
    )
    .unwrap();
    let path = plain(&folder.root);
    failed(&accepted("file.list", &path), ReadError::InvalidName, &path);
}

#[test]
fn a_list_over_the_limit_is_refused_and_never_cut_short() {
    let folder = Folder::new();
    for index in 0..257 {
        folder.file(&format!("{index}"), b"");
    }
    let path = plain(&folder.root);
    failed(&accepted("file.list", &path), ReadError::TooLarge, &path);
}

#[test]
fn no_grant_or_a_grant_for_something_else_refuses_before_any_step() {
    let folder = Folder::new();
    let path = folder.file("a.txt", b"text");
    let root = plain(&folder.root);
    let stop = StopSignal::default();
    let refused = |wire: &[u8], files: &dyn FileHost, asked: &str| {
        let report = run(wire, files, &stop);
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::File(ReadError::Denied))
        );
        assert_eq!(report.refused_file.as_deref(), Some(asked));
        assert!(report.events.is_empty() && report.outputs.is_empty());
    };
    let steps = ["file.read_text", "file.info", "file.exists", "file.list"];
    let asked = |action| if action == "file.list" { &root } else { &path };
    for action in steps {
        let wire = one(action, asked(action));
        refused(&wire, &NoFiles, asked(action));
        // Permission to do one thing is not permission to do another.
        for other in steps {
            let mut grants = FileGrants::for_run(run_key(&wire));
            let node = id("read");
            match other {
                "file.exists" => {
                    let (folder, name) = pick_parent(&path).unwrap();
                    grants.grant_presence(node, asked(action).clone(), folder, name);
                }
                "file.list" => {
                    let folder = pick_folder(&root).unwrap();
                    grants.grant_listing(node, asked(action).clone(), folder);
                }
                _ => grants.grant(node, asked(action).clone(), pick(&path).unwrap()),
            }
            let content = ["file.read_text", "file.info"];
            if action != other && !(content.contains(&action) && content.contains(&other)) {
                refused(&wire, &grants, asked(action));
            }
        }
    }
}

/// Lists a folder and reads each file, or checks each of `lines`.
fn loop_over(list: Json, body: Vec<Json>) -> Vec<u8> {
    wire(
        &[
            ("files", "List", "local"),
            ("file", "Text", "local"),
            ("text", "Text", "local"),
            ("found", "Boolean", "local"),
            ("table", "DataTable", "local"),
            ("facts", "Record", "local"),
        ],
        vec![list, each("loop", "files", "file", body)],
    )
}

fn listed(folder: &str, body: Vec<Json>) -> Vec<u8> {
    let list = read_from(
        "list",
        "file.list",
        literal("FolderPath", json!(folder)),
        "files",
    );
    loop_over(list, body)
}

/// A loop over fixed text, which a workflow can compute in any way.
fn over(paths: &[&str], action: &str, to: &str) -> Vec<u8> {
    let split = step(
        "list",
        "text.split",
        json!({"text":literal("Text", json!(paths.join("|"))),
            "delimiter":literal("Text", json!("|"))}),
        json!({"parts":"files"}),
    );
    loop_over(split, vec![read_from("read", action, from("file"), to)])
}

/// Records every content that reaches a step.
struct Watching<'a> {
    inner: &'a FileGrants,
    contents: RefCell<Vec<Vec<u8>>>,
}

impl FileHost for Watching<'_> {
    fn grants(&self, run: &RunKey, claim: FileClaim<'_>) -> bool {
        self.inner.grants(run, claim)
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        let bytes = self.inner.content(read, limit, check)?;
        self.contents.borrow_mut().push(bytes.clone());
        Ok(bytes)
    }

    fn info(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        self.inner.info(read, check)
    }

    fn exists(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<bool, ReadError> {
        self.inner.exists(read, check)
    }

    fn list(
        &self,
        read: FileRead<'_>,
        keep: &dyn Fn(&str) -> bool,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<String>, ReadError> {
        self.inner.list(read, keep, check)
    }
}

#[test]
fn a_loop_reads_every_listed_file_inside_the_granted_folder() {
    let folder = Folder::new();
    folder.file("1.txt", b"one");
    folder.file("2.txt", b"two");
    let root = plain(&folder.root);
    let wire = listed(
        &root,
        vec![
            read_from("read", "file.read_text", from("file"), "text"),
            read_from("facts", "file.info", from("file"), "facts"),
            read_from("found", "file.exists", from("file"), "found"),
        ],
    );
    let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
        panic!("the test workflow must open")
    };
    let needs = file_needs(draft.editor().document());
    assert_eq!(needs[0].path, NeededPath::Literal(root.clone()));
    assert_eq!(needs[0].access, Access::Names);
    assert!(needs[1..]
        .iter()
        .all(|need| need.path == NeededPath::Computed(id("file"))));
    assert_eq!(needs.len(), 4);

    let picked = pick_folder(&root).unwrap();
    let mut grants = FileGrants::for_run(run_key(&wire));
    grants.grant_listing(id("list"), root.clone(), picked.share());
    // The loop is refused as a whole while one step in it has no folder.
    let report = run(&wire, &grants, &StopSignal::default());
    assert_eq!(
        report.terminal,
        Terminal::Rejected(Failure::File(ReadError::Denied))
    );
    assert_eq!(report.rejected_node, Some(id("read")));
    assert_eq!(report.refused_file, None);
    assert!(report.events.is_empty());

    for node in ["read", "facts", "found"] {
        grants.grant_inside(id(node), picked.share());
    }
    let watching = Watching {
        inner: &grants,
        contents: RefCell::default(),
    };
    let report = run(&wire, &watching, &StopSignal::default());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(*watching.contents.borrow(), [b"one", b"two"]);
}

fn inside(wire: &[u8], folder: &str) -> FileGrants {
    let mut grants = FileGrants::for_run(run_key(wire));
    grants.grant_inside(id("read"), pick_folder(folder).unwrap());
    grants
}

#[test]
fn a_computed_path_outside_the_folder_is_refused_and_only_the_step_is_named() {
    let outer = Folder::new();
    let granted = outer.folder("granted");
    let good = outer.file("granted/good.txt", b"good");
    let secret = outer.file("secret.txt", b"private");
    let twin = outer.folder("granted-too");
    outer.file("granted-too/x.txt", b"private");
    let sep = std::path::MAIN_SEPARATOR;
    let bad = [
        secret,
        format!("{granted}{sep}..{sep}secret.txt"),
        format!("{granted}{sep}.{sep}good.txt"),
        format!("{granted}{sep}{sep}good.txt"),
        format!("{twin}{sep}x.txt"),
        granted.clone(),
        "good.txt".into(),
        String::new(),
    ];
    for (action, _) in FILE_STEPS {
        let to = ["text", "facts", "found"];
        let to = to[FILE_STEPS.iter().position(|(id, _)| *id == action).unwrap()];
        for path in &bad {
            let wire = over(&[&good, path], action, to);
            let watching = Watching {
                inner: &inside(&wire, &granted),
                contents: RefCell::default(),
            };
            let report = run(&wire, &watching, &StopSignal::default());
            assert_eq!(
                report.terminal,
                Terminal::Failed(Failure::File(ReadError::OutsideFolder))
            );
            assert_eq!(report.rejected_node, Some(id("read")));
            assert_eq!(report.refused_file, None);
            assert!(report.outputs.is_empty());
            assert!(watching
                .contents
                .borrow()
                .iter()
                .all(|text| text == b"good"));
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn links_never_lead_out_of_the_folder_or_into_a_list() {
    use std::os::unix::fs::symlink;
    let outer = Folder::new();
    let granted = outer.folder("granted");
    outer.file("secret.txt", b"private");
    outer.folder("elsewhere");
    outer.file("elsewhere/x.txt", b"private");
    symlink(
        outer.root.join("secret.txt"),
        outer.root.join("granted/link"),
    )
    .unwrap();
    symlink(outer.root.join("elsewhere"), outer.root.join("granted/dir")).unwrap();
    fs::hard_link(
        outer.root.join("secret.txt"),
        outer.root.join("granted/twin"),
    )
    .unwrap();
    for (name, action, to) in [
        ("link", "file.read_text", "text"),
        ("dir/x.txt", "file.read_text", "text"),
        ("twin", "file.read_text", "text"),
        ("link", "file.info", "facts"),
        ("link", "file.exists", "found"),
        ("dir/x.txt", "file.exists", "found"),
        ("dir/none.txt", "file.exists", "found"),
    ] {
        let path = format!("{granted}/{name}");
        let wire = over(&[&path], action, to);
        let report = run(&wire, &inside(&wire, &granted), &StopSignal::default());
        failed(&report, ReadError::UnverifiedPath, &path);
    }
    assert_eq!(names(&accepted("file.list", &granted)), ["twin"]);
    assert_eq!(
        pick_folder(&outer.path("granted/dir")).err(),
        Some(ReadError::UnverifiedPath)
    );
    for not_a_folder in ["/", "", "relative", &outer.path("secret.txt")] {
        assert_eq!(
            pick_folder(not_a_folder).err(),
            Some(ReadError::UnverifiedPath)
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_folder_replaced_after_the_choice_is_not_read() {
    let outer = Folder::new();
    let granted = outer.folder("granted");
    let path = outer.file("granted/a.txt", b"old");
    let list = one("file.list", &granted);
    let read = over(&[&path], "file.read_text", "text");
    let (listing, reading) = (
        accept(&list, "file.list", &granted),
        inside(&read, &granted),
    );
    fs::rename(&granted, outer.root.join("moved")).unwrap();
    outer.folder("granted");
    outer.file("granted/a.txt", b"new");
    let stop = StopSignal::default();
    failed(
        &run(&list, &listing, &stop),
        ReadError::UnverifiedPath,
        &granted,
    );
    failed(
        &run(&read, &reading, &stop),
        ReadError::UnverifiedPath,
        &path,
    );
}

/// Acts on the n-th check of any read.
struct Between<'a> {
    inner: &'a FileGrants,
    at: usize,
    seen: Cell<usize>,
    act: &'a dyn Fn(),
}

impl Between<'_> {
    fn check(&self, check: &ReadCheck<'_>) -> Result<(), ReadError> {
        self.seen.set(self.seen.get() + 1);
        if self.seen.get() == self.at {
            (self.act)();
        }
        check()
    }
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
        self.inner.content(read, limit, &|| self.check(check))
    }

    fn info(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        self.inner.info(read, &|| self.check(check))
    }

    fn exists(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<bool, ReadError> {
        self.inner.exists(read, &|| self.check(check))
    }

    fn list(
        &self,
        read: FileRead<'_>,
        keep: &dyn Fn(&str) -> bool,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<String>, ReadError> {
        self.inner.list(read, keep, &|| self.check(check))
    }
}

/// Runs once per check of the read and returns how many runs did not succeed.
fn at_every_check(
    wire: &[u8],
    grants: impl Fn() -> FileGrants,
    act: impl Fn(&StopSignal),
    expected: impl Fn(&RunReport),
) -> usize {
    let mut ended = 0;
    for at in 1.. {
        let stop = StopSignal::default();
        let files = Between {
            inner: &grants(),
            at,
            seen: Cell::new(0),
            act: &|| act(&stop),
        };
        let report = run(wire, &files, &stop);
        if files.seen.get() < at {
            assert_eq!(report.terminal, Terminal::Succeeded);
            return ended;
        }
        expected(&report);
        ended += usize::from(report.terminal != Terminal::Succeeded);
    }
    unreachable!()
}

#[test]
fn stop_at_any_point_of_any_read_ends_the_run_without_output() {
    let folder = Folder::new();
    let path = folder.file("a.txt", &[b'x'; 700]);
    let book = folder.file("a.xlsx", &book(&[&["Item"], &["Tea"]]));
    let root = plain(&folder.root);
    let stopped = |report: &RunReport| {
        assert_eq!(report.terminal, Terminal::Stopped);
        assert!(report.outputs.is_empty());
    };
    for (action, asked) in [
        ("file.read_text", &path),
        ("file.checksum", &path),
        ("excel.read_file", &book),
        ("file.info", &path),
        ("file.exists", &path),
        ("file.list", &root),
    ] {
        let wire = one(action, asked);
        let count = at_every_check(
            &wire,
            || accept(&wire, action, asked),
            StopSignal::stop,
            stopped,
        );
        assert!(count >= 3, "{action} has too few checks: {count}");
    }
    let wire = over(&[&path], "file.read_text", "text");
    let count = at_every_check(&wire, || inside(&wire, &root), StopSignal::stop, stopped);
    assert!(
        count > 10,
        "a read inside a folder has too few checks: {count}"
    );
}

// Windows lets nobody write to a file while its content is open.
#[cfg(target_os = "linux")]
#[test]
fn a_file_in_the_folder_that_changes_during_the_read_is_named() {
    let folder = Folder::new();
    let root = plain(&folder.root);
    let path = folder.path("a.txt");
    let wire = over(&[&path, &path], "file.read_text", "text");
    let version = Cell::new(b'a');
    let grants = || {
        fs::write(&path, [version.get(); 700]).unwrap();
        inside(&wire, &root)
    };
    let changed = at_every_check(
        &wire,
        grants,
        |_| {
            std::thread::sleep(std::time::Duration::from_millis(12));
            version.set(if version.get() == b'a' { b'b' } else { b'a' });
            fs::write(&path, [version.get(); 700]).unwrap();
        },
        |report| {
            if report.terminal != Terminal::Succeeded {
                failed(report, ReadError::Changed, &path);
            }
        },
    );
    assert!(changed > 20, "too few changes were noticed: {changed}");
}

#[test]
fn a_folder_input_is_a_request_that_still_needs_the_grant() {
    let folder = Folder::new();
    folder.file("a.txt", b"");
    let root = plain(&folder.root);
    let wire = wire(
        &[("where", "FolderPath", "input"), ("out", "List", "output")],
        vec![read_from("read", "file.list", from("where"), "out")],
    );
    let with = |files: &dyn FileHost| {
        Run {
            wire: &wire,
            columns: &[],
            files,
            stop: &StopSignal::default(),
            inputs: HashMap::<Id, _>::from([(id("where"), Value::FolderPath(root.clone()))]),
        }
        .report()
    };
    assert_eq!(
        with(&NoFiles).terminal,
        Terminal::Rejected(Failure::File(ReadError::Denied))
    );
    assert_eq!(names(&with(&accept(&wire, "file.list", &root))), ["a.txt"]);
}

fn book(rows: &[&[&str]]) -> Vec<u8> {
    workbook::xlsx(&[("Data", &workbook::rows(rows))], &[])
}

#[test]
fn a_granted_workbook_becomes_the_table_of_later_steps() {
    let folder = Folder::new();
    let rows: &[&[&str]] = &[
        &["Region", "Item"],
        &["North", "Tea"],
        &["South", "Ink"],
        &["North", "Pen"],
    ];
    let old = old_workbook::xls(
        &[(
            "Data",
            (0..8)
                .flat_map(|n| old_workbook::shared(n / 2, n % 2, u32::from(n)))
                .collect(),
        )],
        &rows.concat(),
    );
    for (name, bytes) in [("orders.xlsx", book(rows)), ("orders.xls", old)] {
        let path = folder.file(name, &bytes);
        let steps = vec![
            read_from(
                "read",
                "excel.read_file",
                literal("FilePath", json!(path)),
                "orders",
            ),
            filter("keep", "orders", &[("Region", "eq", "North")], "out"),
        ];
        let wire = wire(
            &[
                ("orders", "DataTable", "local"),
                ("out", "DataTable", "output"),
            ],
            steps,
        );
        let columns = ["Region", "Item"].map(|name| (column("orders", name), name.to_owned()));
        let with = |files: &dyn FileHost| {
            Run {
                wire: &wire,
                columns: &columns,
                files,
                stop: &StopSignal::default(),
                inputs: HashMap::new(),
            }
            .report()
        };
        let report = with(&accept(&wire, "excel.read_file", &path));
        assert_eq!(
            output(&report, "out"),
            ["Region|Item", "North|Tea", "North|Pen"]
        );
        let report = with(&NoFiles);
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::File(ReadError::Denied))
        );
        assert_eq!(report.refused_file.as_deref(), Some(path.as_str()));
        assert!(report.events.is_empty());
    }
}

#[test]
fn a_workbook_is_refused_by_name_and_never_by_its_content() {
    let folder = Folder::new();
    for (bytes, error) in [
        (b"Region,Item\n".to_vec(), ReadError::InvalidWorkbook),
        (book(&[&["Region", "Region"]]), ReadError::InvalidHeader),
        (
            workbook::xlsx(&[("Other", "")], &[]),
            ReadError::MissingSheet,
        ),
        (
            vec![b'P'; MAX_TABLE_FILE_BYTES + 1],
            too_big(MAX_TABLE_FILE_BYTES),
        ),
    ] {
        let path = folder.file("private.xlsx", &bytes);
        failed(&accepted("excel.read_file", &path), error, &path);
    }
    // Sheet and Range are read from the step only, and a bad one stops the run early.
    let path = folder.file("good.xlsx", &book(&[&["Region"], &["North"]]));
    for (key, value) in [
        ("range", literal("Text", json!("Sheet1!A1:B2"))),
        ("range", from("typed")),
        ("sheet", from("typed")),
    ] {
        let mut read = read_from(
            "read",
            "excel.read_file",
            literal("FilePath", json!(path)),
            "out",
        );
        read["inputs"][key] = value;
        let wire = wire(
            &[("typed", "Text", "input"), ("out", "DataTable", "output")],
            vec![read],
        );
        let report = run(
            &wire,
            &accept(&wire, "excel.read_file", &path),
            &StopSignal::default(),
        );
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::UnsupportedOption(key))
        );
        assert_eq!(report.rejected_node, Some(id("read")));
    }
}
