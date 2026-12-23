//! Exact Editor-authored V2 JSON Pointer flows, not host-value injection.
use lensweft_editor::{
    workflow::{decode, JsonLiteral, JsonValue, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Request, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn append(d: &mut WorkflowDraft, node: &str, left: Option<&str>, action: Action) {
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("extract-flow"),
            revision: d.editor().document().revision(),
            scope: vec![],
            left: left.map(id),
            right: None,
        },
        node_id: id(node),
        action,
    })
    .unwrap();
}
fn draft(path: &str, version: u32) -> WorkflowDraft {
    let variables = [
        ("parsed", Scope::Local),
        ("out", Scope::Output),
        ("root", Scope::Output),
    ]
    .map(|(name, scope)| Variable {
        id: id(name),
        name: "Same caption".into(),
        scope,
        ty: Scalar::Json,
    });
    let mut d = WorkflowDraft::new(
        "Parse and extract",
        EditorSession::new(
            WorkflowDocument::with_variables(id("extract-flow"), 1, vec![], variables.into())
                .unwrap(),
        ),
    );
    append(
        &mut d,
        "parse",
        None,
        Action::catalog(
            "data.parse_json",
            1,
            Bindings {
                inputs: [(
                    "text".into(),
                    Input::Text(r#"{"a/b":[null,900719925474099312345]}"#.into()),
                )]
                .into(),
                outputs: [("value".into(), id("parsed"))].into(),
            },
        )
        .unwrap(),
    );
    let source = if version == 2 {
        Input::Variable(id("parsed"))
    } else {
        Input::Json(JsonLiteral::parse("true").unwrap())
    };
    append(
        &mut d,
        "extract",
        Some("parse"),
        Action::catalog(
            "data.extract_json",
            version,
            Bindings {
                inputs: [
                    ("value".into(), source),
                    ("path".into(), Input::Text(path.into())),
                ]
                .into(),
                outputs: [("value".into(), id("out"))].into(),
            },
        )
        .unwrap(),
    );
    append(
        &mut d,
        "literal",
        Some("extract"),
        Action::catalog(
            "data.extract_json",
            2,
            Bindings {
                inputs: [
                    (
                        "value".into(),
                        Input::Json(JsonLiteral::parse(r#"{"z":null}"#).unwrap()),
                    ),
                    ("path".into(), Input::Text("".into())),
                ]
                .into(),
                outputs: [("value".into(), id("root"))].into(),
            },
        )
        .unwrap(),
    );
    d
}
fn execute(
    d: &WorkflowDraft,
    host: &HashMap<Id, Value>,
) -> lensweft_runtime::runtime_v1::RunReport {
    let wire = d.to_bytes().unwrap();
    let control = StopSignal::default().control();
    run(Request {
        workflow: &wire,
        workflow_id: &id("extract-flow"),
        revision: d.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 33,
        inputs: host,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}
#[test]
fn authored_parse_then_extract_v2_preserves_exact_typed_value_and_literal_root() {
    let d = draft("/a~1b/1", 2);
    let wire = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let report = execute(&reopened, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    let [(out_id, Value::Json(out)), (root_id, Value::Json(root))] = report.outputs.as_slice()
    else {
        panic!("exact typed outputs")
    };
    assert_eq!(out_id, &id("out"));
    assert_eq!(out.as_value().to_string(), "900719925474099312345");
    assert_eq!(root_id, &id("root"));
    assert_eq!(root.as_value().to_string(), r#"{"z":null}"#);
    assert_eq!(report.events.len(), 6);
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().history_state(), history);
}
#[test]
fn pointer_missing_and_v1_opaque_and_host_injection_never_publish_partial_output() {
    let bad = draft("/a~1b/9", 2);
    let bad_wire = bad.to_bytes().unwrap();
    let history = bad.editor().history_state();
    let report = execute(&bad, &HashMap::new());
    assert!(matches!(report.terminal, Terminal::Failed(_)));
    assert!(report.outputs.is_empty());
    assert_eq!(bad.to_bytes().unwrap(), bad_wire);
    assert_eq!(bad.editor().history_state(), history);
    let v1 = draft("opaque $.x", 1);
    let report = execute(&v1, &HashMap::new());
    assert_eq!(
        report.terminal,
        Terminal::Rejected(Failure::UnsupportedAction)
    );
    assert!(report.outputs.is_empty() && report.events.is_empty());
    let d = draft("/a~1b/0", 2);
    let host = HashMap::from([(
        id("parsed"),
        Value::Json(JsonValue::parse("false").unwrap()),
    )]);
    let report = execute(&d, &host);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
    assert!(report.outputs.is_empty() && report.events.is_empty());
    let report = execute(&d, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(&report.outputs[0].1,Value::Json(value) if value.as_value().is_null()));
}
