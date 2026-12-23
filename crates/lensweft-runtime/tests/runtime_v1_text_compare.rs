//! Real Editor and Runtime composition for the exact approved Text comparison.
use lensweft_catalog::{TEXT_COMPARE_ID, TEXT_COMPARE_MAX_BYTES};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Phase, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn declaration(key: &str, scope: Scope, ty: Scalar) -> Variable {
    Variable {
        id: id(key),
        name: "Same caption".into(),
        ty,
        scope,
    }
}

fn empty() -> WorkflowDraft {
    let document = WorkflowDocument::with_variables(
        id("compare_flow"),
        1,
        vec![],
        vec![
            declaration("external", Scope::Input, Scalar::Text),
            declaration("left_text", Scope::Local, Scalar::Text),
            declaration("right_text", Scope::Output, Scalar::Text),
            declaration("boolean", Scope::Output, Scalar::Boolean),
            declaration("other_bool", Scope::Local, Scalar::Boolean),
            declaration("wrong", Scope::Output, Scalar::Text),
            declaration("readonly_bool", Scope::Input, Scalar::Boolean),
        ],
    )
    .unwrap();
    WorkflowDraft::new("Text comparison", EditorSession::new(document))
}

fn comparison(
    left: Input,
    right: Input,
    operator: Input,
    output: &str,
) -> Result<Action, EditError> {
    Action::catalog(
        TEXT_COMPARE_ID,
        1,
        Bindings {
            inputs: [
                ("left".into(), left),
                ("right".into(), right),
                ("operator".into(), operator),
            ]
            .into(),
            outputs: [("result".into(), id(output))].into(),
        },
    )
}

fn text(value: &str) -> Input {
    Input::Text(value.into())
}

fn trim(value: &str, output: &str) -> Action {
    Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), text(value))].into(),
            outputs: [("text".into(), id(output))].into(),
        },
    )
    .unwrap()
}

fn insert(
    draft: &mut WorkflowDraft,
    node: &str,
    left: Option<&str>,
    action: Action,
) -> Result<(), EditError> {
    let doc = draft.editor().document();
    let slot = InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: left.map(id),
        right: None,
    };
    draft.dispatch(Command::InsertAction {
        slot,
        node_id: id(node),
        action,
    })
}

fn run_draft(draft: &WorkflowDraft, inputs: &HashMap<Id, Value>) -> RunReport {
    let wire = draft.to_bytes().unwrap();
    let control = StopSignal::default().control();
    run(Request {
        workflow: &wire,
        workflow_id: draft.editor().document().id(),
        revision: draft.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 7,
        inputs,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}

#[test]
fn authored_compare_accepts_exact_prior_text_producers_reopens_and_runs_without_mutating() {
    let mut draft = empty();
    insert(
        &mut draft,
        "left_trim",
        None,
        trim("  Đơn/2026 ", "left_text"),
    )
    .unwrap();
    insert(
        &mut draft,
        "right_trim",
        Some("left_trim"),
        trim("  Đơn/2026 ", "right_text"),
    )
    .unwrap();
    let before = draft.editor().document().body().to_vec();
    let history = draft.editor().history_state();
    insert(
        &mut draft,
        "compare",
        Some("right_trim"),
        comparison(
            Input::Variable(id("left_text")),
            Input::Variable(id("right_text")),
            text("eq"),
            "boolean",
        )
        .unwrap(),
    )
    .unwrap();
    let wire = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("approved compare must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let report = run_draft(&reopened, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.rejected_node, None);
    assert_eq!(
        report
            .events
            .iter()
            .map(|event| (event.node.as_str(), event.phase))
            .collect::<Vec<_>>(),
        [
            ("left_trim", Phase::Started),
            ("left_trim", Phase::Completed),
            ("right_trim", Phase::Started),
            ("right_trim", Phase::Completed),
            ("compare", Phase::Started),
            ("compare", Phase::Completed),
        ]
    );
    assert!(matches!(&report.outputs[..],
        [(right, Value::Text(value)), (output, Value::Boolean(true))]
        if right == &id("right_text") && value == "Đơn/2026" && output == &id("boolean")));
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().undo_depth(), 3);
    let revision = draft.editor().document().revision();
    let delete = Command::DeleteAction {
        workflow: id("compare_flow"),
        revision,
        scope: vec![],
        node_id: id("left_trim"),
    };
    assert_eq!(draft.dispatch(delete), Err(EditError::InvalidScope));
    assert_eq!(draft.to_bytes().unwrap(), wire);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), before);
    assert_eq!(draft.editor().history_state(), history);
}

#[test]
fn exact_literals_operator_and_writable_boolean_are_closed_and_saved_edit_is_atomic() {
    for (left, right, op) in [
        (Input::Boolean(true), text("x"), text("eq")),
        (text("x"), Input::Integer(1), text("eq")),
        (text("x"), text("x"), text("EQ")),
        (text("x"), text("x"), Input::Variable(id("external"))),
        (
            text(&"é".repeat(TEXT_COMPARE_MAX_BYTES / 2 + 1)),
            text("x"),
            text("eq"),
        ),
    ] {
        assert_eq!(
            comparison(left, right, op, "boolean"),
            Err(EditError::InvalidBinding)
        );
    }
    let mut draft = empty();
    let initial = draft.to_bytes().unwrap();
    let invalid = comparison(text("x"), text("x"), text("eq"), "wrong").unwrap();
    assert_eq!(
        insert(&mut draft, "compare", None, invalid),
        Err(EditError::InvalidBinding)
    );
    let readonly = comparison(text("x"), text("x"), text("eq"), "readonly_bool").unwrap();
    assert_eq!(
        insert(&mut draft, "compare", None, readonly),
        Err(EditError::InvalidScope)
    );
    assert_eq!(draft.to_bytes().unwrap(), initial);
    let forward = comparison(
        Input::Variable(id("left_text")),
        text("x"),
        text("eq"),
        "boolean",
    )
    .unwrap();
    assert_eq!(
        insert(&mut draft, "compare", None, forward),
        Err(EditError::InvalidScope)
    );
    assert_eq!(draft.to_bytes().unwrap(), initial);
    insert(
        &mut draft,
        "compare",
        None,
        comparison(text("é"), text("e\u{301}"), text("eq"), "boolean").unwrap(),
    )
    .unwrap();
    let saved = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert!(matches!(&run_draft(&draft, &HashMap::new()).outputs[..],
        [(output, Value::Boolean(false))] if output == &id("boolean")));
    let change = |revision, value| Command::SetBinding {
        workflow: id("compare_flow"),
        revision,
        node_id: id("compare"),
        binding: Binding::Field {
            action: TEXT_COMPARE_ID.into(),
            version: 1,
            change: Change::Input {
                key: "operator".into(),
                value: Some(text(value)),
            },
        },
    };
    let revision = draft.editor().document().revision();
    assert_eq!(
        draft.dispatch(change(revision, "invalid")),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.to_bytes().unwrap(), saved);
    assert_eq!(draft.editor().history_state(), history);
    draft.dispatch(change(revision, "ne")).unwrap();
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("saved compare must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert!(matches!(&run_draft(&reopened, &HashMap::new()).outputs[..],
        [(output, Value::Boolean(true))] if output == &id("boolean")));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), history);
}

#[test]
fn host_text_reference_is_exact_and_oversized_or_wrong_type_is_never_published() {
    let mut draft = empty();
    insert(
        &mut draft,
        "compare",
        None,
        comparison(
            Input::Variable(id("external")),
            text("/"),
            text("contains"),
            "boolean",
        )
        .unwrap(),
    )
    .unwrap();
    let wire = draft.to_bytes().unwrap();
    let input = |value| HashMap::from([(id("external"), value)]);
    let success = run_draft(&draft, &input(Value::Text("A/B".into())));
    assert_eq!(success.terminal, Terminal::Succeeded);
    assert!(matches!(&success.outputs[..], [(out, Value::Boolean(true))] if out == &id("boolean")));
    for value in [
        Value::Boolean(true),
        Value::Text("x".repeat(TEXT_COMPARE_MAX_BYTES + 1)),
    ] {
        let repeat = run_draft(&draft, &input(value));
        assert!(matches!(
            repeat.terminal,
            Terminal::Rejected(Failure::InvalidBinding | Failure::Limit)
        ));
        assert!(repeat.outputs.is_empty());
        assert!(repeat.events.is_empty());
    }
    assert_eq!(draft.to_bytes().unwrap(), wire);
}
