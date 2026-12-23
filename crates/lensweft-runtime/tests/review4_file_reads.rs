//! Review of file reads in a run: what a refusal shows, what a missing folder
//! means, and a folder that is swapped away and back during one read.
#![cfg(any(target_os = "linux", windows))]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/folder.rs"]
mod folder;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use folder::*;
use lensweft_runtime::{file_grants::FileGrants, runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::json;
use std::{cell::Cell, collections::HashMap, fs, path::Path};
use tables::*;

fn run(wire: &[u8], files: &dyn FileHost) -> RunReport {
    Run {
        wire,
        columns: &[],
        files,
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report()
}

/// `file.read_text` gives the path of the next step, as a file that holds the
/// name of another file does.
#[test]
fn a_refused_path_that_was_read_from_a_file_does_not_show_that_file() {
    let folder = Folder::new();
    let private = "Synthetic payroll\nPerson One: 1000\nPerson Two: 2000\n";
    let path = folder.file("payroll.txt", private.as_bytes());
    let wire = wire(
        &[("text", "Text", "local"), ("facts", "Record", "output")],
        vec![
            read_from(
                "first",
                "file.read_text",
                literal("FilePath", json!(path)),
                "text",
            ),
            read_from("second", "file.info", from("text"), "facts"),
        ],
    );
    let mut grants = FileGrants::for_run(run_key(&wire));
    grants.grant(id("first"), path.clone(), pick(&path).unwrap());
    grants.grant_inside(id("second"), pick_folder(&plain(&folder.root)).unwrap());
    let report = run(&wire, &grants);
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::File(ReadError::OutsideFolder))
    );
    assert_eq!(report.rejected_node, Some(id("second")));
    let shown = report.refused_file.unwrap_or_default();
    assert!(
        !shown.contains("Person One: 1000"),
        "the report shows the content of a file: {shown:?}"
    );
}

fn computed(path: &str, action: &str, kind: &str) -> Vec<u8> {
    wire(
        &[("path", "Text", "local"), ("out", kind, "output")],
        vec![
            step(
                "set",
                "text.trim",
                json!({"text":literal("Text", json!(path))}),
                json!({"text":"path"}),
            ),
            read_from("read", action, from("path"), "out"),
        ],
    )
}

fn inside(wire: &[u8], folder: &str) -> FileGrants {
    let mut grants = FileGrants::for_run(run_key(wire));
    grants.grant_inside(id("read"), pick_folder(folder).unwrap());
    grants
}

/// The same workflow must give the same answer on every system.
#[test]
fn a_file_in_a_missing_subfolder_does_not_exist() {
    let folder = Folder::new();
    let path = [folder.path("2026"), "june.csv".into()].join(std::path::MAIN_SEPARATOR_STR);
    let wire = computed(&path, "file.exists", "Boolean");
    let report = run(&wire, &inside(&wire, &plain(&folder.root)));
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(report.outputs[0].1, Value::Boolean(false)));
}

/// Another program that acts on the n-th check of a read.
struct Between<'a> {
    inner: FileGrants,
    seen: Cell<usize>,
    act: &'a dyn Fn(usize),
}

impl Between<'_> {
    fn check(&self, check: &ReadCheck<'_>) -> Result<(), ReadError> {
        self.seen.set(self.seen.get() + 1);
        (self.act)(self.seen.get());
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

/// `true` when both renames happened. A system may refuse to rename a folder
/// that a run holds, which is the best answer.
fn swap(granted: &Path, aside: &Path, other: &Path) -> bool {
    if fs::rename(granted, aside).is_err() {
        return false;
    }
    if fs::rename(other, granted).is_err() {
        fs::rename(aside, granted).unwrap();
        return false;
    }
    true
}

/// Puts another folder in place of the granted one at every check, and the
/// granted one back at every later check. `judge` sees each finished report.
fn swapped_at_every_check(
    wire: &[u8],
    grants: impl Fn(&str) -> FileGrants,
    folder: &Folder,
    judge: impl Fn(&RunReport, &str),
) {
    let [granted, aside, other] = ["granted", "aside", "other"].map(|name| folder.root.join(name));
    let swaps = Cell::new(0);
    for away in 1.. {
        let mut checks = 0;
        for back in away + 1.. {
            let is_away = Cell::new(false);
            let files = Between {
                inner: grants(&plain(&granted)),
                seen: Cell::new(0),
                act: &|now| {
                    if now == away {
                        is_away.set(swap(&granted, &aside, &other));
                        swaps.set(swaps.get() + usize::from(is_away.get()));
                    } else if now == back && is_away.get() {
                        is_away.set(!swap(&granted, &other, &aside));
                    }
                },
            };
            let report = run(wire, &files);
            checks = files.seen.get();
            drop(files);
            if is_away.get() {
                assert!(swap(&granted, &other, &aside), "could not put it back");
            }
            judge(&report, &format!("away at {away}, back at {back}"));
            if checks < back {
                break;
            }
        }
        if checks < away {
            assert!(cfg!(windows) || swaps.get() > 0);
            return;
        }
    }
}

fn two_folders() -> Folder {
    let folder = Folder::new();
    folder.folder("granted");
    folder.folder("other");
    folder.file("granted/mine.txt", b"mine");
    folder.file("other/private.txt", b"private");
    folder
}

#[test]
fn a_folder_swapped_away_and_back_never_lists_the_names_of_another() {
    let folder = two_folders();
    let granted = folder.path("granted");
    let wire = wire(
        &[("out", "List", "output")],
        vec![read_from(
            "read",
            "file.list",
            literal("FolderPath", json!(granted)),
            "out",
        )],
    );
    let grants = |path: &str| {
        let mut grants = FileGrants::for_run(run_key(&wire));
        grants.grant_listing(id("read"), granted.clone(), pick_folder(path).unwrap());
        grants
    };
    swapped_at_every_check(&wire, grants, &folder, |report, when| {
        for (_, value) in &report.outputs {
            let Value::ListText(names) = value else {
                panic!("a list")
            };
            assert!(
                !names.iter().any(|name| name.ends_with("private.txt")),
                "{when}: listed a folder that nobody granted: {names:?}"
            );
        }
    });
}

#[test]
fn a_folder_swapped_away_and_back_never_answers_for_another() {
    let folder = two_folders();
    let path = [folder.path("granted"), "private.txt".into()].join(std::path::MAIN_SEPARATOR_STR);
    let wire = computed(&path, "file.exists", "Boolean");
    swapped_at_every_check(
        &wire,
        |granted| inside(&wire, granted),
        &folder,
        |report, when| {
            assert!(
                !report
                    .outputs
                    .iter()
                    .any(|(_, value)| matches!(value, Value::Boolean(true))),
                "{when}: found a file in a folder that nobody granted"
            );
        },
    );
}

/// The whole content of the granted file, or nothing.
#[test]
fn a_folder_swapped_away_and_back_never_reads_the_file_of_another() {
    let folder = two_folders();
    folder.file("other/mine.txt", b"theirs");
    let path = [folder.path("granted"), "mine.txt".into()].join(std::path::MAIN_SEPARATOR_STR);
    let wire = computed(&path, "file.read_text", "Text");
    swapped_at_every_check(
        &wire,
        |granted| inside(&wire, granted),
        &folder,
        |report, when| {
            for (_, value) in &report.outputs {
                assert!(
                    matches!(value, Value::Text(text) if text == "mine"),
                    "{when}: read a file that nobody granted"
                );
            }
        },
    );
}
