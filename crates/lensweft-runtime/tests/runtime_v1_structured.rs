//! End-to-end Runtime V1 structured results on Editor-authored wire only.
//! Pure in-memory data, no file, clock, external provider or persisted mutation.
use lensweft_editor::{
    workflow::{decode, JsonValue, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Phase, Request, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(text: &str) -> Id {
    Id::new(text).unwrap()
}

fn declaration(key: &str, scope: Scope, ty: Scalar) -> Variable {
    Variable {
        id: id(key),
        name: "Identical caption".into(),
        scope,
        ty,
    }
}

fn insert(draft: &mut WorkflowDraft, node: &str, left: Option<&str>, action: Action) {
    let document = draft.editor().document();
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: document.id().clone(),
                revision: document.revision(),
                scope: vec![],
                left: left.map(id),
                right: None,
            },
            node_id: id(node),
            action,
        })
        .unwrap();
}

fn authored() -> WorkflowDraft {
    let mut draft = WorkflowDraft::new(
        "Structured values",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("structured"),
                5,
                vec![],
                vec![
                    declaration("parsed", Scope::Output, Scalar::Json),
                    declaration("parts", Scope::Output, Scalar::List),
                    declaration("source", Scope::Input, Scalar::Text),
                ],
            )
            .unwrap(),
        ),
    );
    // Deliberately opposite to declaration order; publication remains
    // declaration-ordered, while the trace retains physical execution order.
    insert(
        &mut draft,
        "split",
        None,
        Action::catalog(
            "text.split",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Text("::Đơn::::2026::".into())),
                    ("delimiter".into(), Input::Text("::".into())),
                ]
                .into(),
                outputs: [("parts".into(), id("parts"))].into(),
            },
        )
        .unwrap(),
    );
    insert(
        &mut draft,
        "parse",
        Some("split"),
        Action::catalog(
            "data.parse_json",
            1,
            Bindings {
                inputs: [("text".into(), Input::Variable(id("source")))].into(),
                outputs: [("value".into(), id("parsed"))].into(),
            },
        )
        .unwrap(),
    );
    draft
}

#[test]
fn authored_split_and_parse_publish_only_complete_typed_results() {
    let draft = authored();
    assert_eq!(draft.editor().undo_depth(), 2);
    let wire = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("expected editable authored structured actions");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(
        reopened.editor().document().body(),
        draft.editor().document().body()
    );
    assert_eq!(
        reopened.editor().document().variables(),
        draft.editor().document().variables()
    );
    assert_eq!(reopened.editor().undo_depth(), 0);
    let text = r#"{"student":"Đơn","n":900719925474099312345,"items":[true,null]}"#;
    let exact = JsonValue::parse(text).unwrap();
    let control = StopSignal::default().control();
    let host = HashMap::from([(id("source"), Value::Text(text.into()))]);
    let report = run(Request {
        workflow: &wire,
        workflow_id: &id("structured"),
        revision: 7,
        revision_hash: Sha256::digest(&wire).into(),
        generation: 23,
        inputs: &host,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.rejected_node, None);
    let [(json_key, Value::Json(value)), (parts_key, Value::ListText(parts))] =
        report.outputs.as_slice()
    else {
        panic!("expected exact typed outputs in declaration order");
    };
    assert_eq!(json_key, &id("parsed"));
    assert_eq!(value.as_value(), exact.as_value());
    assert_eq!(parts_key, &id("parts"));
    assert_eq!(parts, &vec!["", "Đơn", "", "2026", ""]);
    assert_eq!(
        report
            .events
            .iter()
            .map(|event| (event.node.as_str(), event.phase))
            .collect::<Vec<_>>(),
        [
            ("split", Phase::Started),
            ("split", Phase::Completed),
            ("parse", Phase::Started),
            ("parse", Phase::Completed),
        ]
    );
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 2);
}

#[test]
fn admitted_invalid_json_never_publishes_the_preceding_complete_list() {
    let draft = authored();
    let wire = draft.to_bytes().unwrap();
    let control = StopSignal::default().control();
    let history = draft.editor().history_state();
    let host = HashMap::from([(
        id("source"),
        Value::Text(r#"{"secret":1,"secret":2}"#.into()),
    )]);
    let report = run(Request {
        workflow: &wire,
        workflow_id: &id("structured"),
        revision: 7,
        revision_hash: Sha256::digest(&wire).into(),
        generation: 24,
        inputs: &host,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert!(matches!(
        report.terminal,
        Terminal::Failed(Failure::InvalidBinding)
    ));
    assert!(report.outputs.is_empty());
    assert_eq!(
        report
            .events
            .iter()
            .map(|event| (event.node.as_str(), event.phase))
            .collect::<Vec<_>>(),
        [
            ("split", Phase::Started),
            ("split", Phase::Completed),
            ("parse", Phase::Started)
        ]
    );
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
}

#[test]
fn missing_host_value_and_stale_pin_refuse_before_any_structured_step() {
    let draft = authored();
    let wire = draft.to_bytes().unwrap();
    let control = StopSignal::default().control();
    let host = HashMap::new();
    for (pin, failure) in [
        (Sha256::digest(&wire).into(), Failure::MissingValue),
        ([0; 32], Failure::StaleRevision),
    ] {
        let report = run(Request {
            workflow: &wire,
            workflow_id: &id("structured"),
            revision: 7,
            revision_hash: pin,
            generation: 25,
            inputs: &host,
            control: &control,
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        });
        assert_eq!(report.terminal, Terminal::Rejected(failure));
        assert!(report.outputs.is_empty());
        assert!(report.events.is_empty());
    }
}

#[test]
fn host_structured_values_do_not_expand_text_input_or_output_authority() {
    let draft = authored();
    let wire = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let values = [
        HashMap::from([(id("source"), Value::Json(JsonValue::parse("true").unwrap()))]),
        HashMap::from([(
            id("source"),
            Value::ListText(vec!["not a text input".into()]),
        )]),
        HashMap::from([(
            id("parsed"),
            Value::Json(JsonValue::parse("false").unwrap()),
        )]),
    ];
    for host in &values {
        let control = StopSignal::default().control();
        let report = run(Request {
            workflow: &wire,
            workflow_id: &id("structured"),
            revision: 7,
            revision_hash: Sha256::digest(&wire).into(),
            generation: 26,
            inputs: host,
            control: &control,
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        });
        assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
        assert!(report.outputs.is_empty());
        assert!(report.events.is_empty());
    }
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
}
