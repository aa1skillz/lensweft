//! The request of a Write text file step, before anything could write it.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_runtime::{file_write_plan::*, runtime_v1::*};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use tables::*;

const PATH: &str = r"C:\Reports\Tháng 12\ngày.txt";

fn write(path: Json, content: Json) -> Json {
    step(
        "write",
        "file.write_text",
        json!({"path":path,"text":content,"collision":literal("Text", json!("fail_if_exists"))}),
        json!({"file":"made"}),
    )
}

fn workflow(body: Vec<Json>) -> Vec<u8> {
    wire(
        &[
            ("where", "FilePath", "input"),
            ("what", "Text", "input"),
            ("inner", "Text", "local"),
            ("made", "FilePath", "output"),
        ],
        body,
    )
}

fn literals(path: &str, content: &str) -> Vec<u8> {
    workflow(vec![write(
        literal("FilePath", json!(path)),
        literal("Text", json!(content)),
    )])
}

fn plan(wire: &[u8], inputs: Vec<(&str, Value)>) -> Result<FileWritePlan, PlanError> {
    let inputs = inputs.into_iter();
    let inputs = inputs.map(|(name, value)| (id(name), value)).collect();
    FileWritePlan::prepare(wire, &run_key(wire), &inputs)
}

fn refused(wire: &[u8], inputs: Vec<(&str, Value)>) -> PlanError {
    plan(wire, inputs).err().expect("the plan must be refused")
}

#[test]
fn the_exact_text_and_path_are_planned() {
    // A mark at the start and every line end belong to the text of the user.
    for content in ["", "a\r\nb\nc\r", "\u{feff}Đơn hàng\0 🐦 ", "  "] {
        let wire = literals(PATH, content);
        let made = plan(&wire, vec![]).ok().unwrap();
        assert_eq!(made.bytes(), content.as_bytes());
        assert_eq!((made.path(), made.node()), (PATH, &id("write")));
        assert!(*made.run() == run_key(&wire));

        let wire = workflow(vec![write(from("where"), from("what"))]);
        let inputs = vec![
            ("where", Value::FilePath(PATH.into())),
            ("what", Value::Text(content.into())),
        ];
        let made = plan(&wire, inputs).ok().unwrap();
        assert_eq!((made.path(), made.bytes()), (PATH, content.as_bytes()));
    }
}

#[test]
fn a_changed_request_is_not_the_confirmed_one() {
    let wire = workflow(vec![write(from("where"), from("what"))]);
    let make = |wire: &[u8], run: &RunKey, path: &str, content: &str| {
        let inputs = HashMap::from([
            (id("where"), Value::FilePath(path.into())),
            (id("what"), Value::Text(content.into())),
        ]);
        FileWritePlan::prepare(wire, run, &inputs).ok().unwrap()
    };
    let run = run_key(&wire);
    let confirmed = make(&wire, &run, PATH, "one").fingerprint();
    assert!(make(&wire, &run, PATH, "one").is_confirmed_by(&confirmed));

    let mut again = run.clone();
    again.generation += 1;
    let renamed = String::from_utf8(wire.clone()).unwrap();
    let renamed = renamed.replace(r#""id":"write""#, r#""id":"other""#);
    let renamed = renamed.into_bytes();
    assert_ne!(renamed, wire);
    for other in [
        make(&wire, &run, PATH, "two"),
        make(&wire, &run, PATH, "one "),
        make(&wire, &run, &PATH.to_uppercase(), "one"),
        make(&wire, &again, PATH, "one"),
        make(&renamed, &run_key(&renamed), PATH, "one"),
    ] {
        assert!(!other.is_confirmed_by(&confirmed));
    }
}

#[test]
fn only_the_pinned_revision_is_planned() {
    let wire = literals(PATH, "one");
    let run = run_key(&wire);
    let prepare = |wire: &[u8], run: &RunKey| {
        FileWritePlan::prepare(wire, run, &HashMap::new())
            .err()
            .unwrap()
    };
    assert_eq!(prepare(&literals(PATH, "two"), &run), PlanError::Stale);
    let mut later = run.clone();
    later.revision += 1;
    assert_eq!(prepare(&wire, &later), PlanError::Stale);
    let mut other = run.clone();
    other.workflow_id = id("other");
    assert_eq!(prepare(&wire, &other), PlanError::Stale);
    let broken = b"{}".to_vec();
    let mut broken_run = run;
    broken_run.revision_hash = Sha256::digest(&broken).into();
    assert_eq!(prepare(&broken, &broken_run), PlanError::InvalidWorkflow);
}

#[test]
fn other_shapes_of_a_workflow_are_refused() {
    let one = || {
        write(
            literal("FilePath", json!(PATH)),
            literal("Text", json!("one")),
        )
    };
    let set = step(
        "set",
        "var.set",
        json!({"value":literal("Text", json!("x"))}),
        json!({"value":"inner"}),
    );
    let mut second = one();
    second["id"] = json!("second");
    let computed = write(literal("FilePath", json!(PATH)), from("inner"));
    let list = step(
        "split",
        "text.split",
        json!({"text":literal("Text", json!("a")),"delimiter":literal("Text", json!(","))}),
        json!({"parts":"parts"}),
    );
    for (at, body) in [
        vec![],
        vec![set.clone()],
        vec![set.clone(), one()],
        vec![one(), second],
    ]
    .into_iter()
    .enumerate()
    {
        let error = refused(&workflow(body), vec![]);
        assert_eq!(error, PlanError::Unsupported, "body {at}");
    }
    // The Editor does not open a file whose Write step takes a computed text.
    let computed = refused(&workflow(vec![set, computed]), vec![]);
    assert_eq!(computed, PlanError::InvalidWorkflow);
    let looped = tables::wire(
        &[
            ("parts", "List", "local"),
            ("item", "Text", "local"),
            ("made", "FilePath", "local"),
        ],
        vec![list, each("each", "parts", "item", vec![one()])],
    );
    assert_eq!(refused(&looped, vec![]), PlanError::Unsupported);

    let mut newer = one();
    newer["version"] = json!(2);
    let mut other = one();
    other["inputs"]["collision"] = literal("Text", json!("overwrite"));
    let mut encoded = one();
    encoded["inputs"]["encoding"] = literal("Text", json!("utf-16"));
    for step in [newer, other, encoded] {
        let wire = workflow(vec![step]);
        assert!(plan(&wire, vec![]).is_err());
    }
}

#[test]
fn inputs_must_be_exactly_those_of_the_step() {
    let wire = workflow(vec![write(from("where"), from("what"))]);
    let path = || ("where", Value::FilePath(PATH.into()));
    let content = || ("what", Value::Text("one".into()));
    assert!(plan(&wire, vec![path(), content()]).is_ok());
    for inputs in [
        vec![],
        vec![path()],
        vec![content()],
        vec![path(), ("what", Value::Integer(1))],
        vec![("where", Value::Text(PATH.into())), content()],
        vec![path(), content(), ("inner", Value::Text("x".into()))],
    ] {
        assert_eq!(refused(&wire, inputs), PlanError::Input);
    }
    let fixed = literals(PATH, "one");
    assert_eq!(refused(&fixed, vec![content()]), PlanError::Input);
}

#[test]
fn the_text_has_a_limit() {
    let wire = workflow(vec![write(literal("FilePath", json!(PATH)), from("what"))]);
    let sized = |len: usize| {
        let content = "đ".repeat(len / 2) + &"x".repeat(len % 2);
        plan(&wire, vec![("what", Value::Text(content))])
    };
    assert_eq!(
        sized(MAX_WRITE_TEXT_BYTES).ok().unwrap().bytes().len(),
        MAX_WRITE_TEXT_BYTES
    );
    assert_eq!(
        sized(MAX_WRITE_TEXT_BYTES + 1).err(),
        Some(PlanError::TooLarge)
    );
}

#[test]
fn only_plain_paths_of_text_files_are_planned() {
    let at = |path: &str| {
        let wire = workflow(vec![write(from("where"), literal("Text", json!("x")))]);
        plan(&wire, vec![("where", Value::FilePath(path.into()))])
            .map(|made| assert_eq!(made.path(), path))
    };
    let long = |len: usize| format!(r"C:\{}.txt", "a".repeat(len - 7));
    let deep = |len: usize| format!(r"C:\{}\b.txt", "a".repeat(len - 3));
    // The bird is one letter for a person and two units for Windows.
    let bird = |count: usize| format!(r"C:\{}.txt", "🐦".repeat(count));
    for good in [
        r"C:\a.txt",
        r"z:\A b\.hidden\c.d.TXT",
        r"C:\COM\COM10\console.txt",
        r"C:\com1x\Đơn hàng (1).txt",
        &long(258),
        &deep(194),
        &bird(125),
    ] {
        assert_eq!(at(good), Ok(()), "{good}");
    }
    for bad in [
        "",
        "a.txt",
        r"\a.txt",
        r"C:a.txt",
        "C:/a.txt",
        r"C:\a/b.txt",
        r"\\server\share\a.txt",
        r"\\?\C:\a.txt",
        r"\\.\C:\a.txt",
        r"Đ:\a.txt",
        r"C:\",
        r"C:\a",
        r"C:\a.csv",
        r"C:\.txt",
        r"C:\a.txt\",
        r"C:\\a.txt",
        r"C:\.\a.txt",
        r"C:\b\..\a.txt",
        r"C:\b.\a.txt",
        r"C:\b \a.txt",
        r"C:\ b\a.txt",
        r"C:\a.txt ",
        r"C:\a.txt.",
        r"C:\a.txt:b.txt",
        r"C:\b:c\a.txt",
        r"C:\a*.txt",
        r"C:\a?.txt",
        r#"C:\"a".txt"#,
        r"C:\<a>.txt",
        r"C:\a|b.txt",
        "C:\\a\0.txt",
        "C:\\a\n.txt",
        r"C:\NUL.txt",
        r"C:\con .b.txt",
        r"C:\aux\a.txt",
        r"C:\Lpt9.txt",
        r"C:\COM¹.txt",
        r"C:\conout$.txt",
        &long(260),
        &deep(195),
        &bird(126),
    ] {
        assert_eq!(at(bad), Err(PlanError::Destination), "{bad:?}");
    }
}

/// The plan opens no way for a run: the step is still not one it can do.
#[test]
fn a_run_still_refuses_the_step() {
    assert!(!is_supported("file.write_text", 1));
    let folder = tempfile::tempdir().unwrap();
    let target = folder.path().join("a.txt");
    let wire = literals(target.to_str().unwrap(), "one");
    let report = Run {
        wire: &wire,
        columns: &[],
        files: &NoFiles,
        stop: &StopSignal::default(),
        inputs: HashMap::new(),
    }
    .report();
    assert!(matches!(report.terminal, Terminal::Rejected(_)));
    assert!(report.events.is_empty() && report.outputs.is_empty());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}
