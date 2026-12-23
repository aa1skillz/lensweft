//! Exact authored V36 Text transformation workflow.
use lensweft_catalog::TEXT_TRANSFORM_MAX_BYTES;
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
            declaration("length", Scope::Output, Scalar::Integer),
            declaration("other_bool", Scope::Local, Scalar::Boolean),
            declaration("wrong", Scope::Output, Scalar::Text),
            declaration("readonly_length", Scope::Input, Scalar::Integer),
        ],
    )
    .unwrap();
    WorkflowDraft::new("Text comparison", EditorSession::new(document))
}

fn transform(
    action: &str,
    source: Input,
    setting: Input,
    output: &str,
) -> Result<Action, EditError> {
    let (setting_key, output_key) = if action == "text.length" {
        ("unit", "length")
    } else {
        ("mode", "text")
    };
    Action::catalog(
        action,
        1,
        Bindings {
            inputs: [("text".into(), source), (setting_key.into(), setting)].into(),
            outputs: [(output_key.into(), id(output))].into(),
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
fn authored_trim_case_length_preserves_unicode_and_exact_pinned_workflow() {
    let mut draft = empty();
    insert(
        &mut draft,
        "trim",
        None,
        trim("  Straße e\u{301}  ", "left_text"),
    )
    .unwrap();
    insert(
        &mut draft,
        "case",
        Some("trim"),
        transform(
            "text.case",
            Input::Variable(id("left_text")),
            text("upper"),
            "right_text",
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut draft,
        "length_node",
        Some("case"),
        transform(
            "text.length",
            Input::Variable(id("right_text")),
            text("unicode_scalar"),
            "length",
        )
        .unwrap(),
    )
    .unwrap();
    let wire = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let report = run_draft(&reopened, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(
        report
            .events
            .iter()
            .map(|e| (e.node.as_str(), e.phase))
            .collect::<Vec<_>>(),
        [
            ("trim", Phase::Started),
            ("trim", Phase::Completed),
            ("case", Phase::Started),
            ("case", Phase::Completed),
            ("length_node", Phase::Started),
            ("length_node", Phase::Completed)
        ]
    );
    assert!(
        matches!(&report.outputs[..], [(out,Value::Text(value)),(integer,Value::Integer(10))] if out == &id("right_text") && value == "STRASSE E\u{301}" && integer == &id("length"))
    );
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
    // Refuse invalid edit atomically; subsequent valid edit then Undo.
    let revision = draft.editor().document().revision();
    let edit = |value| Command::SetBinding {
        workflow: id("compare_flow"),
        revision,
        node_id: id("case"),
        binding: Binding::Field {
            action: "text.case".into(),
            version: 1,
            change: Change::Input {
                key: "mode".into(),
                value: Some(text(value)),
            },
        },
    };
    assert_eq!(
        draft.dispatch(edit("title")),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.to_bytes().unwrap(), wire);
    draft.dispatch(edit("lower")).unwrap();
    assert!(
        matches!(&run_draft(&draft,&HashMap::new()).outputs[..], [(_,Value::Text(v)),(_,Value::Integer(9))] if v == "straße e\u{301}")
    );
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), history);
}
#[test]
fn closed_settings_earlier_proof_writable_outputs_and_alias_fail_closed() {
    for bad in [
        Input::Variable(id("external")),
        text("bytes"),
        Input::Integer(1),
        Input::Boolean(true),
    ] {
        assert_eq!(
            transform("text.length", text("x"), bad, "length"),
            Err(EditError::InvalidBinding)
        );
    }
    assert_eq!(
        transform(
            "text.case",
            Input::Variable(id("right_text")),
            text("upper"),
            "right_text"
        ),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        transform(
            "text.case",
            text(&"x".repeat(TEXT_TRANSFORM_MAX_BYTES + 1)),
            text("upper"),
            "right_text"
        ),
        Err(EditError::InvalidBinding)
    );
    let mut draft = empty();
    let wire = draft.to_bytes().unwrap();
    for (action, error) in [
        (
            transform(
                "text.length",
                Input::Variable(id("left_text")),
                text("unicode_scalar"),
                "length",
            )
            .unwrap(),
            EditError::InvalidScope,
        ),
        (
            transform("text.length", text(""), text("unicode_scalar"), "wrong").unwrap(),
            EditError::InvalidBinding,
        ),
        (
            transform(
                "text.length",
                text(""),
                text("unicode_scalar"),
                "readonly_length",
            )
            .unwrap(),
            EditError::InvalidScope,
        ),
    ] {
        assert_eq!(insert(&mut draft, "x", None, action), Err(error));
        assert_eq!(draft.to_bytes().unwrap(), wire);
    }
    insert(
        &mut draft,
        "length_node",
        None,
        transform("text.length", text(""), text("unicode_scalar"), "length").unwrap(),
    )
    .unwrap();
    assert!(matches!(
        &run_draft(&draft, &HashMap::new()).outputs[..],
        [(_, Value::Integer(0))]
    ));
}
#[test]
fn bounded_host_text_and_case_expansion_never_publish_partial_result() {
    let mut draft = empty();
    insert(
        &mut draft,
        "case",
        None,
        transform(
            "text.case",
            Input::Variable(id("external")),
            text("lower"),
            "right_text",
        )
        .unwrap(),
    )
    .unwrap();
    let input = |value| HashMap::from([(id("external"), value)]);
    assert!(
        matches!(&run_draft(&draft,&input(Value::Text("ΟΣ".into()))).outputs[..],[(_,Value::Text(v))] if v == "ος")
    );
    let exact = "a".repeat(TEXT_TRANSFORM_MAX_BYTES);
    assert!(
        matches!(&run_draft(&draft,&input(Value::Text(exact.clone()))).outputs[..],[(_,Value::Text(v))] if v == &exact)
    );
    for value in [
        Value::Boolean(true),
        Value::Text("x".repeat(TEXT_TRANSFORM_MAX_BYTES + 1)),
        Value::Text("İ".repeat(TEXT_TRANSFORM_MAX_BYTES / 2)),
    ] {
        let report = run_draft(&draft, &input(value));
        assert!(
            matches!(
                report.terminal,
                Terminal::Rejected(Failure::InvalidBinding | Failure::Limit)
                    | Terminal::Failed(Failure::Limit)
            ),
            "{:?}",
            report.terminal
        );
        assert!(report.outputs.is_empty());
    }
}
