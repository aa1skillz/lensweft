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

fn pointer_flow(source: Input, paths: &[&str]) -> WorkflowDraft {
    let variable = |name: &str, ty, scope| Variable {
        id: id(name),
        name: "Same caption".into(),
        ty,
        scope,
    };
    let mut variables = vec![variable("host", Scalar::Text, Scope::Input)];
    variables.push(variable("value_0", Scalar::Json, Scope::Local));
    for step in 1..=paths.len() {
        variables.push(variable(
            &format!("value_{step}"),
            Scalar::Json,
            Scope::Output,
        ));
    }
    let doc = WorkflowDocument::with_variables(id("extract-flow"), 1, vec![], variables).unwrap();
    let mut d = WorkflowDraft::new("Pointer", EditorSession::new(doc));
    let action = |name: &str, version, inputs: Vec<(&str, Input)>, out: usize| {
        Action::catalog(
            name,
            version,
            Bindings {
                inputs: inputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
                outputs: [("value".into(), id(&format!("value_{out}")))].into(),
            },
        )
        .unwrap()
    };
    let parse = action("data.parse_json", 1, vec![("text", source)], 0);
    append(&mut d, "step_0", None, parse);
    for (index, path) in paths.iter().enumerate() {
        let inputs = vec![
            ("value", Input::Variable(id(&format!("value_{index}")))),
            ("path", Input::Text((*path).into())),
        ];
        let extract = action("data.extract_json", 2, inputs, index + 1);
        let left = format!("step_{index}");
        append(&mut d, &format!("step_{}", index + 1), Some(&left), extract);
    }
    d
}

#[test]
fn a_json_value_the_run_accepted_can_be_extracted_at_its_root() {
    // Accepted at the 8192-byte limit; written out, each `1e5` grows to `1e+5`.
    let source = format!("[{}]", vec!["1e5"; 2047].join(","));
    assert!(source.len() <= JsonValue::MAX_BYTES);
    let written = JsonValue::parse(&source).unwrap().as_value().to_string();
    assert!(written.len() > JsonValue::MAX_BYTES);
    let host = HashMap::from([(id("host"), Value::Text(source))]);
    let d = pointer_flow(Input::Variable(id("host")), &["", "", "/2046"]);
    let report = execute(&d, &host);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let shown: Vec<_> = report
        .outputs
        .iter()
        .map(|(_, value)| match value {
            Value::Json(value) => value.as_value().to_string(),
            _ => panic!("JSON outputs only"),
        })
        .collect();
    assert_eq!(shown, [written.clone(), written, "1e+5".into()]);
}

#[test]
fn repeated_root_extraction_still_ends_at_the_run_memory_limit() {
    let source = format!("[{}]", vec!["1e5"; 2047].join(","));
    let host = HashMap::from([(id("host"), Value::Text(source))]);
    let d = pointer_flow(Input::Variable(id("host")), &[""; 12]);
    let report = execute(&d, &host);
    assert_eq!(report.terminal, Terminal::Failed(Failure::Limit));
    assert!(report.outputs.is_empty());
}
