//! Saved structured Log messages through the real decoder and run coordinator.
#[allow(dead_code, reason = "shared test helpers")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::{
    workflow::{decode, OpenedWorkflow},
    Binding, CatalogAction, Command, Date, MessagePart, MAX_MESSAGE_PARTS,
};
use lensweft_runtime::{runtime_v1::*, ReadError};
use lensweft_wait::StopSignal;
use serde_json::{json, Value as Json};
use tables::*;

struct Memory;

impl FileHost for Memory {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        true
    }
    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Ok(b"Name\nnever logged\nsecond row\n".to_vec())
    }
}

fn log(message: Json) -> Json {
    step("log", "system.log", json!({"message":message}), json!({}))
}

fn mixed(parts: Json) -> Json {
    log(json!({"kind":"text_parts","parts":parts}))
}

fn run(bytes: &[u8], revision: u64, inputs: Vec<(&str, Value)>) -> RunReport {
    Run {
        wire: bytes,
        columns: &[],
        files: &Memory,
        stop: &StopSignal::default(),
        inputs: inputs
            .into_iter()
            .map(|(name, value)| (id(name), value))
            .collect(),
    }
    .watched_with_key(
        RunKey {
            revision,
            ..run_key(bytes)
        },
        &|_| {},
    )
}

#[test]
fn ordered_typed_parts_round_trip_and_only_count_rows() {
    let message = mixed(json!([
        {"kind":"literal","value":"{name} "},
        {"kind":"text","id":"name"},
        {"kind":"integer","id":"amount"},
        {"kind":"boolean","id":"flag"},
        {"kind":"date","id":"day"},
        {"kind":"literal","value":" rows="},
        {"kind":"row_count","id":"table"}
    ]));
    let bytes = wire(
        &[
            ("name", "Text", "input"),
            ("amount", "Integer", "input"),
            ("flag", "Boolean", "input"),
            ("day", "Date", "input"),
            ("table", "DataTable", "local"),
        ],
        vec![read("read", "a.csv", "table"), message.clone()],
    );
    let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
        panic!()
    };
    let saved = draft.to_bytes().unwrap();
    assert_eq!(
        serde_json::from_slice::<Json>(&saved).unwrap()["body"][1],
        message
    );
    let report = run(
        &saved,
        7,
        vec![
            ("name", Value::Text("Huế {day} ".into())),
            ("amount", Value::Integer(-25)),
            ("flag", Value::Boolean(false)),
            ("day", Value::Date(Date::from_wire("2024-02-29").unwrap())),
        ],
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.log.entries.len(), 1);
    assert_eq!(
        report.log.entries[0].text,
        "{name} Huế {day} -25false2024-02-29 rows=2"
    );
}

#[test]
fn old_bindings_keep_their_shape_and_one_undo_restores_them() {
    for old in [log(literal("Text", json!("{name}"))), log(from("name"))] {
        let bytes = wire(&[("name", "Text", "input")], vec![old.clone()]);
        let OpenedWorkflow::Editable(mut draft) = decode(&bytes).unwrap() else {
            panic!()
        };
        let check = |bytes: Vec<u8>| {
            assert_eq!(
                serde_json::from_slice::<Json>(&bytes).unwrap()["body"][0],
                old
            )
        };
        check(draft.to_bytes().unwrap());
        let parts = vec![
            MessagePart::Literal("Hi ".into()),
            MessagePart::Text(id("name")),
        ];
        draft
            .dispatch(Command::SetBinding {
                workflow: id("demo"),
                revision: 7,
                node_id: id("log"),
                binding: Binding::Catalog(CatalogAction::log_parts(parts).unwrap()),
            })
            .unwrap();
        let saved = draft.to_bytes().unwrap();
        let report = run(
            &saved,
            draft.editor().document().revision(),
            vec![("name", Value::Text("Ada".into()))],
        );
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(report.log.entries[0].text, "Hi Ada");
        draft.dispatch(Command::Undo).unwrap();
        check(draft.to_bytes().unwrap());
    }
}

#[test]
fn invalid_references_or_shapes_are_refused_before_any_step() {
    for parts in [
        json!([]),
        json!([{"kind":"text","id":"missing"}]),
        json!([{"kind":"text","id":"later"}]),
        json!([{"kind":"integer","id":"name"}]),
        json!([{"kind":"text","id":"table"}]),
        json!([{"kind":"secret","id":"name"}]),
        json!([{"kind":"text","id":"name","extra":true}]),
        json!(vec![
            json!({"kind":"text","id":"name"});
            MAX_MESSAGE_PARTS + 1
        ]),
    ] {
        let bytes = wire(
            &[
                ("name", "Text", "input"),
                ("later", "Text", "local"),
                ("table", "DataTable", "local"),
            ],
            vec![
                step(
                    "first",
                    "system.log",
                    json!({"message":literal("Text",json!("before"))}),
                    json!({}),
                ),
                mixed(parts.clone()),
            ],
        );
        assert!(
            !matches!(decode(&bytes), Ok(OpenedWorkflow::Editable(_))),
            "{parts}"
        );
        let report = run(&bytes, 7, vec![("name", Value::Text("test".into()))]);
        assert!(matches!(report.terminal, Terminal::Rejected(_)), "{parts}");
        assert!(report.log.entries.is_empty());
    }
}

#[test]
fn utf8_output_overflow_never_logs_a_partial_message() {
    let bytes = wire(
        &[("name", "Text", "input")],
        vec![mixed(json!([
            {"kind":"text","id":"name"},{"kind":"text","id":"name"}
        ]))],
    );
    for n in [2048, 2049] {
        let report = run(&bytes, 7, vec![("name", Value::Text("é".repeat(n)))]);
        if n == 2048 {
            assert_eq!(report.terminal, Terminal::Succeeded);
            assert_eq!(report.log.entries[0].text.len(), 8192);
        } else {
            assert_eq!(report.terminal, Terminal::Failed(Failure::Limit));
            assert!(report.log.entries.is_empty());
        }
    }
}

#[test]
fn a_renamed_result_must_be_available_on_both_paths() {
    let write = |node: &str| {
        step(
            node,
            "var.set",
            json!({"value":literal("Text",json!(node))}),
            json!({"value":"result"}),
        )
    };
    let workflow = |other: Vec<Json>| {
        let branch = json!({"kind":"if","id":"choice","condition":literal("Boolean",json!(true)),
            "then":[write("left")],"else":other});
        wire(
            &[("result", "Text", "local")],
            vec![branch, mixed(json!([{"kind":"text","id":"result"}]))],
        )
    };
    assert!(!matches!(
        decode(&workflow(vec![])),
        Ok(OpenedWorkflow::Editable(_))
    ));
    let OpenedWorkflow::Editable(mut draft) = decode(&workflow(vec![write("right")])).unwrap()
    else {
        panic!()
    };
    draft
        .dispatch(Command::RenameVariable {
            workflow: id("demo"),
            revision: 7,
            variable: id("result"),
            name: "Renamed".into(),
        })
        .unwrap();
    let report = run(
        &draft.to_bytes().unwrap(),
        draft.editor().document().revision(),
        vec![],
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.log.entries[0].text, "left");
}
