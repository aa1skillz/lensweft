//! Exact authored V37 typed Unicode-index Text workflow.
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
            declaration("index", Scope::Local, Scalar::Integer),
            declaration("substring", Scope::Local, Scalar::Text),
            declaration("repeat", Scope::Local, Scalar::Text),
            declaration("count_out", Scope::Output, Scalar::Integer),
        ],
    )
    .unwrap();
    WorkflowDraft::new("Text comparison", EditorSession::new(document))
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

fn action(name: &str, inputs: &[(&str, Input)], out: (&str, &str)) -> Result<Action, EditError> {
    Action::catalog(
        name,
        1,
        Bindings {
            inputs: inputs
                .iter()
                .map(|(key, v)| ((*key).into(), v.clone()))
                .collect(),
            outputs: [(out.0.into(), id(out.1))].into(),
        },
    )
}
fn reference(value: &str) -> Input {
    Input::Variable(id(value))
}
fn int(n: i64) -> Input {
    Input::Integer(n)
}
#[test]
fn all_five_authored_actions_consume_actual_prior_text_and_integer_in_one_snapshot() {
    let mut d = empty();
    insert(&mut d, "trim", None, trim("  é🍀ab🍀ab  ", "left_text")).unwrap();
    insert(
        &mut d,
        "find",
        Some("trim"),
        action(
            "text.index_of",
            &[("text", reference("left_text")), ("needle", text("🍀"))],
            ("index", "index"),
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        "sub",
        Some("find"),
        action(
            "text.substring",
            &[
                ("text", reference("left_text")),
                ("start", reference("index")),
                ("count", int(3)),
            ],
            ("text", "substring"),
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        "rep",
        Some("sub"),
        action(
            "text.repeat",
            &[("text", reference("substring")), ("count", int(2))],
            ("text", "repeat"),
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        "pad",
        Some("rep"),
        action(
            "text.pad",
            &[
                ("text", reference("repeat")),
                ("width", int(7)),
                ("pad", text("㊙")),
                ("side", text("left")),
            ],
            ("text", "right_text"),
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        "count",
        Some("pad"),
        action(
            "text.count",
            &[("text", reference("right_text")), ("needle", text("🍀ab"))],
            ("count", "count_out"),
        )
        .unwrap(),
    )
    .unwrap();
    let wire = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let result = run_draft(&reopened, &HashMap::new());
    assert_eq!(result.terminal, Terminal::Succeeded);
    assert!(
        matches!(&result.outputs[..],[(textid,Value::Text(t)),(count,Value::Integer(2))] if textid==&id("right_text") && count==&id("count_out") && t=="㊙🍀ab🍀ab")
    );
    assert_eq!(result.events.len(), 12);
    assert_eq!(result.events.last().unwrap().phase, Phase::Completed);
    assert_eq!(d.to_bytes().unwrap(), wire);
    let revision = d.editor().document().revision();
    let edit = |value| Command::SetBinding {
        workflow: id("compare_flow"),
        revision,
        node_id: id("pad"),
        binding: Binding::Field {
            action: "text.pad".into(),
            version: 1,
            change: Change::Input {
                key: "side".into(),
                value: Some(value),
            },
        },
    };
    assert_eq!(
        d.dispatch(edit(text("center"))),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(d.to_bytes().unwrap(), wire);
    d.dispatch(edit(text("right"))).unwrap();
    assert!(
        matches!(&run_draft(&d,&HashMap::new()).outputs[..],[(_,Value::Text(t)),(_,Value::Integer(2))] if t=="🍀ab🍀ab㊙")
    );
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().history_state(), history);
}
#[test]
fn known_invalid_literal_and_alias_rejected_before_mutation() {
    for invalid in [
        action(
            "text.substring",
            &[("text", text("é")), ("start", int(1)), ("count", int(1))],
            ("text", "right_text"),
        ),
        action(
            "text.index_of",
            &[("text", text("x")), ("needle", text(""))],
            ("index", "index"),
        ),
        action(
            "text.repeat",
            &[("text", text("x")), ("count", int(-1))],
            ("text", "right_text"),
        ),
        action(
            "text.repeat",
            &[("text", text("é")), ("count", int(4097))],
            ("text", "right_text"),
        ),
        action(
            "text.pad",
            &[
                ("text", text("x")),
                ("width", int(2)),
                ("pad", text("ab")),
                ("side", text("left")),
            ],
            ("text", "right_text"),
        ),
        action(
            "text.pad",
            &[
                ("text", text("x")),
                ("width", int(8192)),
                ("pad", text("é")),
                ("side", text("right")),
            ],
            ("text", "right_text"),
        ),
        action(
            "text.count",
            &[("text", text("x")), ("needle", text(""))],
            ("count", "count_out"),
        ),
        action(
            "text.substring",
            &[
                ("text", reference("right_text")),
                ("start", int(0)),
                ("count", int(0)),
            ],
            ("text", "right_text"),
        ),
        action(
            "text.repeat",
            &[("text", text("x")), ("count", text("1"))],
            ("text", "right_text"),
        ),
    ] {
        assert_eq!(invalid, Err(EditError::InvalidBinding));
    }
    let mut d = empty();
    let wire = d.to_bytes().unwrap();
    let a = action(
        "text.repeat",
        &[("text", reference("left_text")), ("count", int(1))],
        ("text", "right_text"),
    )
    .unwrap();
    assert_eq!(insert(&mut d, "rep", None, a), Err(EditError::InvalidScope));
    assert_eq!(d.to_bytes().unwrap(), wire);
}
#[test]
fn unresolved_bounds_fail_without_partial_outputs_and_scalar_end_is_valid() {
    let mut d = empty();
    insert(
        &mut d,
        "sub",
        None,
        action(
            "text.substring",
            &[
                ("text", reference("external")),
                ("start", int(1)),
                ("count", int(0)),
            ],
            ("text", "right_text"),
        )
        .unwrap(),
    )
    .unwrap();
    let run = |v| run_draft(&d, &HashMap::from([(id("external"), Value::Text(v))]));
    assert!(matches!(&run("é".into()).outputs[..],[(_,Value::Text(t))] if t.is_empty()));
    let rejected = run("".into());
    assert!(matches!(
        rejected.terminal,
        Terminal::Failed(Failure::InvalidBinding)
    ));
    assert!(rejected.outputs.is_empty());
}
