//! The preview of one step gives what a run up to it gives, and reads the files
//! once while only that step changes.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/typed.rs"]
mod typed;

use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    time::{Duration, Instant},
};
use tables::{each, from, id, literal, output, read, run_key, step, wire};
use typed::{rule, typed, typed_filter, typed_sort};

struct Files {
    reads: Cell<usize>,
    text: RefCell<&'static str>,
    open: Cell<bool>,
    knows_version: Cell<bool>,
    /// The number that the host gives to its present choice of files.
    selection: Cell<u64>,
}

impl FileHost for Files {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        self.open.get()
    }

    fn version(&self, read: FileRead<'_>, _: &ReadCheck<'_>) -> Option<FileVersion> {
        self.knows_version.get().then(|| {
            FileVersion::new(
                [0; 24],
                self.text.borrow().len(),
                std::time::UNIX_EPOCH,
                read.path.to_owned(),
            )
        })
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        self.reads.set(self.reads.get() + 1);
        Ok(self.text.borrow().as_bytes().to_vec())
    }
}

struct Form {
    files: Files,
    kept: StepPreview,
    stop: StopSignal,
    stop_after: Option<String>,
    change_on: Option<(&'static str, Phase, bool)>,
}

impl Form {
    fn new() -> Self {
        Self {
            files: Files {
                reads: Cell::new(0),
                text: RefCell::new("word,id\na,1\nb,2\na,3\n"),
                open: Cell::new(true),
                knows_version: Cell::new(true),
                selection: Cell::new(1),
            },
            kept: StepPreview::default(),
            stop: StopSignal::default(),
            stop_after: None,
            change_on: None,
        }
    }

    fn show(&mut self, wire: &[u8], inputs: Vec<(&str, Value)>, step: &str) -> PartialRun {
        self.either(wire, inputs, step, true)
    }

    fn either(
        &mut self,
        wire: &[u8],
        inputs: Vec<(&str, Value)>,
        step: &str,
        preview: bool,
    ) -> PartialRun {
        let key = run_key(wire);
        let inputs: HashMap<_, _> = inputs.into_iter().map(|(k, v)| (id(k), v)).collect();
        let request = Request {
            workflow: wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &inputs,
            control: &self.stop.control(),
            deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
        };
        let host = Host {
            columns: &[],
            files: &self.files,
            ..Host::default()
        };
        if preview {
            let selection = self.files.selection.get();
            let changed = Cell::new(false);
            let deliver = |update: StepUpdate| {
                if self
                    .change_on
                    .as_ref()
                    .is_some_and(|(node, phase, repeat)| {
                        update.event.node.as_str() == *node
                            && update.event.phase == *phase
                            && (!changed.replace(true) || *repeat)
                    })
                {
                    let mut text = self.files.text.borrow_mut();
                    *text = if text.len() == "word,id\na,22\n".len() {
                        "word,id\na,1\n"
                    } else {
                        "word,id\na,22\n"
                    };
                }
                if self.stop_after.as_deref() == Some(update.event.node.as_str())
                    && update.event.phase == Phase::Completed
                {
                    self.stop.stop();
                }
            };
            preview_step(
                request,
                host,
                &id(step),
                selection,
                &mut self.kept,
                &deliver,
            )
        } else {
            run_up_to(request, host, &id(step), &|_| {})
        }
    }

    fn reads(&self) -> usize {
        self.files.reads.get()
    }
}

const VARIABLES: [(&str, &str, &str); 9] = [
    ("raw", "DataTable", "local"),
    ("some", "DataTable", "local"),
    ("out", "DataTable", "output"),
    ("parts", "List", "local"),
    ("item", "Text", "local"),
    ("word", "Text", "output"),
    ("flag", "Boolean", "input"),
    ("asked", "Text", "input"),
    ("other", "Text", "input"),
];

fn of(body: Vec<Json>) -> Vec<u8> {
    wire(&VARIABLES, body)
}

fn keep(word: &str) -> Json {
    keep_by("word", word)
}

fn keep_by(column: &str, word: &str) -> Json {
    let rules = [rule(
        "raw",
        column,
        &typed::text(false),
        "eq",
        &[typed(word)],
    )];
    typed_filter("keep", "raw", ["all", "keep"], &rules, "some")
}

fn text(name: &str, value: Json, to: &str) -> Json {
    let mut set = step(
        name,
        "var.set",
        json!({ "value": value }),
        json!({"value":to}),
    );
    set["version"] = json!(2);
    set
}

fn words(value: &str) -> Json {
    literal("Text", json!(value))
}

fn split() -> Json {
    step(
        "split",
        "text.split",
        json!({"text":words("x|y|z"),"delimiter":words("|")}),
        json!({"parts":"parts"}),
    )
}

fn started(run: &PartialRun) -> Vec<&str> {
    let events = run.report.events.iter();
    let started = events.filter(|event| event.phase == Phase::Started);
    started.map(|event| event.node.as_str()).collect()
}

#[test]
fn a_changed_step_runs_alone_on_the_kept_tables() {
    let mut form = Form::new();
    let before = || read("read", "a.csv", "raw");
    let run = form.show(&of(vec![before(), keep("a")]), vec![], "keep");
    assert_eq!(run.report.terminal, Terminal::Succeeded);
    assert_eq!(output(&run.report, "some"), ["word|id", "a|1", "a|3"]);
    assert_eq!(started(&run), ["read", "keep"]);

    // Other rules and a step after it.
    let later = typed_sort(
        "later",
        "some",
        &[("nothing", "asc", typed::text(false))],
        "out",
    );
    let changed = of(vec![before(), keep("b"), later]);
    let run = form.show(&changed, vec![], "keep");
    assert!(run.reached && run.rounds.is_empty());
    assert_eq!(output(&run.report, "some"), ["word|id", "b|2"]);
    assert_eq!((started(&run), form.reads()), (vec!["keep"], 1));
    let [size] = &run.report.tables[..] else {
        panic!("only the table of the step")
    };
    assert_eq!((size.rows, &size.source_rows[..]), (1, &[3][..]));

    // A step that fails leaves the tables for the next change.
    let wrong = keep_by("nothing", "b");
    let run = form.show(&of(vec![before(), wrong]), vec![], "keep");
    let missing = Terminal::Failed(Failure::MissingColumn);
    assert_eq!((run.report.terminal, run.reached), (missing, false));
    assert!(form.show(&changed, vec![], "keep").reached);
    assert_eq!(form.reads(), 1);

    // Asked for, the file is read again.
    *form.files.text.borrow_mut() = "word,id\nb,9\n";
    form.kept.clear();
    assert!(form.kept.is_empty());
    let run = form.show(&changed, vec![], "keep");
    assert_eq!(output(&run.report, "some"), ["word|id", "b|9"]);
    assert_eq!(form.reads(), 2);
}

#[test]
fn a_read_inside_a_loop_with_unknown_version_is_not_reused() {
    let mut form = Form::new();
    form.files.knows_version.set(false);
    let wire = of(vec![
        split(),
        each(
            "loop",
            "parts",
            "item",
            vec![read("read", "a.csv", "raw"), keep("a")],
        ),
    ]);
    for value in ["7", "8"] {
        *form.files.text.borrow_mut() = if value == "7" {
            "word,id\na,7\n"
        } else {
            "word,id\na,8\n"
        };
        let run = form.show(&wire, vec![], "keep");
        assert_eq!(
            output(&run.report, "some"),
            ["word|id", &format!("a|{value}")]
        );
    }
    assert!(form.reads() >= 2);
}

#[test]
fn a_change_before_the_step_or_of_an_answer_makes_everything_new() {
    let mut form = Form::new();
    let with = |path: &str, to: Json| {
        of(vec![
            read("read", path, "raw"),
            text("set", from("asked"), "word"),
            text("keep", to, "item"),
        ])
    };
    let answers = |asked: &str| vec![("asked", Value::Text(asked.into()))];
    let first = with("a.csv", words("1"));
    for (wire, inputs, reads) in [
        (&first, answers("one"), 1),
        (&first, answers("one"), 1),
        (&first, answers("two"), 2),
        (&with("b.csv", words("1")), answers("two"), 3),
    ] {
        let run = form.show(wire, inputs, "keep");
        assert!(run.reached);
        assert_eq!(form.reads(), reads);
    }
    // An answer that only the step uses is new, the others are the same.
    let mut two = answers("two");
    two.push(("other", Value::Text("o".into())));
    let wire = with("b.csv", from("other"));
    let run = form.show(&wire, two, "keep");
    assert!(matches!(&run.report.outputs[..], [(_, Value::Text(text))] if text == "o"));
    assert_eq!(form.reads(), 3);
    // Another step has its own tables.
    assert!(form.show(&wire, answers("two"), "set").reached);
    assert_eq!(form.reads(), 4);
}

#[test]
fn a_step_that_replaces_a_variable_can_be_shown_again() {
    let mut form = Form::new();
    let body = |value: &str| {
        of(vec![
            text("old", words("old"), "word"),
            text("new", words(value), "word"),
        ])
    };
    for value in ["1", "2", "3"] {
        let run = form.show(&body(value), vec![], "new");
        assert!(matches!(&run.report.outputs[..], [(_, Value::Text(text))] if text == value));
    }
}

#[test]
fn inside_a_loop_the_first_round_is_shown_and_named() {
    let mut form = Form::new();
    let choose = json!({"id":"if","kind":"if","version":2,"condition":from("flag"),
        "then":[text("show", from("item"), "word")],"else":[]});
    let body = vec![keep("a"), choose];
    let wire = of(vec![
        read("read", "a.csv", "raw"),
        split(),
        each("loop", "parts", "item", body),
    ]);
    let flag = |value| vec![("flag", Value::Boolean(value))];
    for again in [false, true] {
        let run = form.show(&wire, flag(true), "show");
        assert!(run.reached);
        assert!(matches!(&run.report.outputs[..], [(_, Value::Text(text))] if text == "x"));
        assert_eq!(run.rounds, [(id("loop"), 3)]);
        assert_eq!(started(&run) == ["show"], again);
        let run = form.either(&wire, flag(true), "show", false);
        assert_eq!((run.reached, run.rounds), (true, vec![(id("loop"), 3)]));
    }
    // The other way: nothing to show, nothing is kept, and still only the first
    // of three rounds was tried.
    let run = form.show(&wire, flag(false), "show");
    assert_eq!(
        (run.report.terminal, run.reached),
        (Terminal::Succeeded, false)
    );
    assert_eq!(run.rounds, [(id("loop"), 3)]);
    assert!(run.report.outputs.is_empty() && form.kept.is_empty());
    // An If and a loop have no preview.
    for container in ["if", "loop"] {
        let run = form.show(&wire, flag(true), container);
        let refused = Terminal::Rejected(Failure::UnsupportedAction);
        assert_eq!((run.report.terminal, run.reached), (refused, false));
    }
}

#[test]
fn a_kept_table_does_not_outlive_the_consent_or_a_stop() {
    let mut form = Form::new();
    let wire = of(vec![read("read", "a.csv", "raw"), keep("a")]);
    assert!(form.show(&wire, vec![], "keep").reached);
    form.files.open.set(false);
    let run = form.show(&wire, vec![], "keep");
    let denied = Terminal::Rejected(Failure::File(ReadError::Denied));
    assert_eq!((run.report.terminal, run.reached), (denied, false));
    assert!(run.report.outputs.is_empty());
    assert!(form.kept.is_empty());

    form.files.open.set(true);
    form.stop.stop();
    let run = form.show(&wire, vec![], "keep");
    assert_eq!(
        (run.report.terminal, run.reached),
        (Terminal::Stopped, false)
    );
    assert!(run.report.outputs.is_empty());
}

#[test]
fn nobody_waits_for_a_pause() {
    let mut form = Form::new();
    let pause = json!({"id":"wait","kind":"action","action":"system.wait","version":2,
        "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":15_000}}},
        "outputs":{}});
    let wire = of(vec![pause, text("show", words("x"), "word")]);
    let start = Instant::now();
    for step in ["show", "wait"] {
        assert!(form.show(&wire, vec![], step).reached);
    }
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn another_choice_of_files_reads_again_under_the_same_path() {
    let mut form = Form::new();
    let wire = of(vec![read("read", "a.csv", "raw"), keep("a")]);
    assert!(form.show(&wire, vec![], "keep").reached);
    *form.files.text.borrow_mut() = "word,id\na,7\n";
    form.files.selection.set(2);
    let run = form.show(&wire, vec![], "keep");
    assert_eq!(output(&run.report, "some"), ["word|id", "a|7"]);
    assert_eq!(form.reads(), 2);
}

/// The steps before it are the same, but not its place.
#[test]
fn a_step_that_moved_into_another_arm_or_loop_is_run_from_the_start() {
    let show = || text("show", words("x"), "word");
    let choose = |then: Vec<Json>, other: Vec<Json>| {
        json!({"id":"if","kind":"if","version":2,"condition":literal("Boolean", json!(true)),
            "then":then,"else":other})
    };
    let mut form = Form::new();
    for (body, reached) in [
        (vec![choose(vec![show()], vec![])], true),
        (vec![choose(vec![], vec![show()])], false),
        (vec![choose(vec![], vec![]), show()], true),
        (vec![choose(vec![], vec![show()])], false),
    ] {
        assert_eq!(form.show(&of(body), vec![], "show").reached, reached);
    }
    let outside = of(vec![split(), each("loop", "parts", "item", vec![]), show()]);
    let inside = of(vec![split(), each("loop", "parts", "item", vec![show()])]);
    assert!(form.show(&outside, vec![], "show").rounds.is_empty());
    let run = form.show(&inside, vec![], "show");
    assert_eq!((run.reached, run.rounds), (true, vec![(id("loop"), 3)]));
    // Refused before anything ran: nothing of the last call is left.
    let run = form.show(&inside, vec![("asked", Value::Text("?".into()))], "show");
    assert!(!run.reached && run.rounds.is_empty());
}

#[test]
fn a_stop_right_after_the_step_shows_no_result() {
    let mut form = Form::new();
    let wire = of(vec![read("read", "a.csv", "raw"), keep("a")]);
    form.stop_after = Some("keep".into());
    let run = form.show(&wire, vec![], "keep");
    assert_eq!(
        (run.report.terminal, run.reached),
        (Terminal::Stopped, false)
    );
    assert!(run.report.outputs.is_empty());
    // The next form visit has its own stop and the same tables.
    form.stop = StopSignal::default();
    form.stop_after = None;
    assert!(form.show(&wire, vec![], "keep").reached);
    assert_eq!(form.reads(), 1);
}

/// The step first writes a variable that a step before it wrote, then reads it.
#[test]
fn a_replaced_variable_has_its_old_value_for_the_changed_step() {
    let mut form = Form::new();
    let body = |last: Json| of(vec![text("old", words("old"), "word"), last]);
    let run = form.show(&body(text("new", words("1"), "word")), vec![], "new");
    assert!(run.reached);
    let run = form.show(&body(text("new", from("word"), "item")), vec![], "new");
    assert!(matches!(&run.report.outputs[..], [(_, Value::Text(text))] if text == "old"));
}

/// Kept tables count for the limit of a run in every call, once.
#[test]
fn kept_texts_are_charged_like_those_of_a_new_run() {
    let mut form = Form::new();
    let long = "x".repeat(8000);
    let body = |own: &str| {
        let mut steps: Vec<_> = (0..7)
            .map(|at| text(&format!("long-{at}"), words(&long), "item"))
            .collect();
        steps.push(text("rest", words(&long[..2000]), "item"));
        steps.push(text("show", words(own), "word"));
        of(steps)
    };
    for _ in 0..4 {
        assert!(form.show(&body("short"), vec![], "show").reached);
    }
    // 58,000 bytes are kept, and a run has 65,536.
    let wire = body(&long);
    let kept = form.show(&wire, vec![], "show").report.terminal;
    let new = form.either(&wire, vec![], "show", false).report.terminal;
    assert_eq!((kept, new), (Terminal::Failed(Failure::Limit), new));
    assert!(form.show(&body("short"), vec![], "show").reached);
}

#[test]
fn jumping_before_a_preview_target_neither_runs_it_nor_caches_the_prefix() {
    let mut form = Form::new();
    for kind in ["continue", "break", "stop"] {
        let jump = json!({"id":"jump","kind":kind,"version":1});
        let body = vec![jump, text("target", from("item"), "word")];
        let wire = of(vec![split(), each("loop", "parts", "item", body)]);
        for preview in [true, false] {
            let result = form.either(&wire, vec![], "target", preview);
            assert_eq!(
                result.report.terminal,
                if kind == "stop" {
                    Terminal::WorkflowStopped
                } else {
                    Terminal::Succeeded
                }
            );
            assert!(!result.reached && form.kept.is_empty());
            assert_eq!(started(&result), ["split", "loop", "jump"]);
        }
        assert!(form.either(&wire, vec![], "jump", false).reached);
    }
}

#[cfg(target_os = "linux")]
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/folder.rs"]
mod folder;

#[cfg(target_os = "linux")]
#[test]
fn a_kept_preview_rechecks_changed_replaced_and_removed_files() {
    use lensweft_runtime::file_grants::FileGrants;
    use std::fs;

    let directory = folder::Folder::new();
    for change in ["changed", "replaced", "removed"] {
        let path = directory.file("read.csv", b"word,id\na,1\n");
        let wire = of(vec![read("read", &path, "raw"), keep("a")]);
        let key = run_key(&wire);
        let original = folder::pick(&path).unwrap();
        let mut kept = StepPreview::default();
        let control = StopSignal::default().control();
        let inputs = HashMap::new();
        let request = || Request {
            workflow: &wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &inputs,
            control: &control,
            deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
        };
        let mut show = |selected: &lensweft_runtime::SelectedFile| {
            let mut files = FileGrants::for_run(key.clone());
            files.grant(id("read"), path.clone(), selected.share().unwrap());
            let host = Host {
                files: &files,
                ..Host::default()
            };
            preview_step(request(), host, &id("keep"), 1, &mut kept, &|_| {})
        };
        assert_eq!(output(&show(&original).report, "some"), ["word|id", "a|1"]);
        assert_eq!(started(&show(&original)), ["keep"]);
        match change {
            "changed" => fs::write(&path, b"word,id\na,22\n").unwrap(),
            "replaced" => {
                let replacement = directory.file("new.csv", b"word,id\na,2\n");
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                fs::File::options()
                    .write(true)
                    .open(&replacement)
                    .unwrap()
                    .set_modified(modified)
                    .unwrap();
                fs::rename(replacement, &path).unwrap();
            }
            "removed" => fs::remove_file(&path).unwrap(),
            _ => unreachable!(),
        }
        let stale = show(&original);
        assert!(
            matches!(stale.report.terminal, Terminal::Failed(Failure::File(_))),
            "{change}"
        );
        assert!(stale.report.outputs.is_empty(), "{change}");
        if change != "removed" {
            let picked = folder::pick(&path).unwrap();
            let current = show(&picked);
            let value = if change == "changed" { "a|22" } else { "a|2" };
            assert_eq!(output(&current.report, "some"), ["word|id", value]);
        }
    }
}

#[test]
fn preview_never_publishes_two_versions_of_the_same_path() {
    let mut form = Form::new();
    let path = r"C:\choice.csv";
    let wire = of(vec![
        read("first", path, "raw"),
        read("second", path, "out"),
    ]);
    form.change_on = Some(("second", Phase::Started, true));
    let result = form.show(&wire, vec![], "second");
    assert_eq!(
        result.report.terminal,
        Terminal::Failed(Failure::File(ReadError::Changed))
    );
    assert!(result.report.outputs.is_empty());
    assert!(form.kept.is_empty());
    assert_eq!(form.reads(), 4);
}

#[test]
fn preview_retries_when_a_cached_input_changes_before_publication() {
    let mut form = Form::new();
    let wire = of(vec![read("read", r"C:\choice.csv", "raw"), keep("a")]);
    assert!(form.show(&wire, vec![], "keep").reached);
    form.change_on = Some(("keep", Phase::Completed, false));
    let result = form.show(&wire, vec![], "keep");
    assert_eq!(result.report.terminal, Terminal::Succeeded);
    assert_eq!(output(&result.report, "some"), ["word|id", "a|22"]);
    assert_eq!(form.reads(), 2);
}

fn preview_with(wire: &[u8], files: &dyn FileHost, deliver: &dyn Fn(StepUpdate)) -> PartialRun {
    let key = run_key(wire);
    let request = Request {
        workflow: wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &HashMap::new(),
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(45)).unwrap(),
    };
    let host = Host {
        files,
        ..Host::default()
    };
    preview_step(
        request,
        host,
        &id("keep"),
        1,
        &mut StepPreview::default(),
        deliver,
    )
}

#[cfg(target_os = "linux")]
#[test]
fn a_preview_retry_reads_the_new_version_inside_a_granted_folder() {
    use lensweft_runtime::file_grants::FileGrants;

    let directory = folder::Folder::new();
    let path = directory.file("read.csv", b"word,id\na,1\n");
    let mut source = read("read", &path, "raw");
    source["inputs"]["path"] = from("item");
    let wire = of(vec![text("path", words(&path), "item"), source, keep("a")]);
    let mut grants = FileGrants::for_run(run_key(&wire));
    grants.grant_inside(
        id("read"),
        folder::pick_folder(&folder::plain(&directory.root)).unwrap(),
    );

    let replaced = Cell::new(false);
    let result = preview_with(&wire, &grants, &|update| {
        if update.event.node == id("read")
            && update.event.phase == Phase::Completed
            && !replaced.replace(true)
        {
            let replacement = directory.file("new.csv", b"word,id\na,22\n");
            std::fs::rename(replacement, &path).unwrap();
        }
    });
    assert!(replaced.get());
    assert_eq!(result.report.terminal, Terminal::Succeeded);
    assert_eq!(output(&result.report, "some"), ["word|id", "a|22"]);
}

#[test]
fn a_preview_retry_shares_the_first_attempts_time_budget() {
    let form = Form::new();
    let wire = of(vec![read("read", r"C:\choice.csv", "raw"), keep("a")]);
    let start = Instant::now();
    let tries = Cell::new(0);
    let result = preview_with(&wire, &form.files, &|update| {
        if update.event.node != id("keep") || update.event.phase != Phase::Started {
            return;
        }
        tries.set(tries.get() + 1);
        if tries.get() == 1 {
            std::thread::sleep(Duration::from_secs(28).saturating_sub(start.elapsed()));
            *form.files.text.borrow_mut() = "word,id\na,22\n";
        } else {
            std::thread::sleep(Duration::from_secs(31).saturating_sub(start.elapsed()));
        }
    });
    assert_eq!(tries.get(), 2);
    assert_eq!(result.report.terminal, Terminal::TimedOut);
    assert!(result.report.outputs.is_empty());
}
