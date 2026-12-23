//! V37 public Editor lifecycle; these fixtures never execute an action.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, Date, EditError, EditorSession, Id, Input,
    InsertionSlot, Node, Scalar, Scope, Variable, WorkflowDocument,
};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn bindings(inputs: &[(&str, Input)], outputs: &[(&str, &str)]) -> Bindings {
    Bindings {
        inputs: inputs
            .iter()
            .map(|(key, value)| ((*key).into(), value.clone()))
            .collect(),
        outputs: outputs
            .iter()
            .map(|(key, value)| ((*key).into(), id(value)))
            .collect(),
    }
}

fn civil(s: &str) -> Input {
    Input::Date(Date::from_wire(s).unwrap())
}

fn reference(s: &str) -> Input {
    Input::Variable(id(s))
}

fn variables() -> Vec<Variable> {
    use Scalar::{Boolean, Date, Integer};
    use Scope::{Input, Local, Output};
    [
        ("date_in", Date, Input),
        ("first", Date, Local),
        ("unwritten", Date, Local),
        ("year", Integer, Output),
        ("month", Integer, Output),
        ("day", Integer, Output),
        ("weekday", Integer, Output),
        ("delta", Integer, Output),
        ("matches", Boolean, Output),
    ]
    .into_iter()
    .map(|(key, ty, scope)| Variable {
        id: id(key),
        name: key.into(),
        ty,
        scope,
    })
    .collect()
}

fn draft(body: Vec<Node>) -> Result<WorkflowDraft, EditError> {
    let document = WorkflowDocument::with_variables(id("dates"), 7, body, variables())?;
    Ok(WorkflowDraft::new(
        "Civil date authoring",
        EditorSession::new(document),
    ))
}

fn action(identity: &str, bindings: Bindings) -> Action {
    Action::catalog(identity, 1, bindings).unwrap()
}

fn producer() -> Action {
    action(
        "date.boundary",
        bindings(
            &[
                ("value", civil("2024-02-29")),
                ("which", Input::Text("start_of_month".into())),
            ],
            &[("date", "first")],
        ),
    )
}

fn components(source: Input) -> Action {
    action(
        "date.components",
        bindings(
            &[("value", source)],
            &[("year", "year"), ("month", "month"), ("day", "day")],
        ),
    )
}

fn node(name: &str, action: Action) -> Node {
    Node::Action {
        id: id(name),
        action,
    }
}

fn slot(draft: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    let document = draft.editor().document();
    InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}

fn insert(draft: &mut WorkflowDraft, name: &str, left: Option<&str>, action: Action) {
    draft
        .dispatch(Command::InsertAction {
            slot: slot(draft, left, None),
            node_id: id(name),
            action,
        })
        .unwrap();
}

fn set_component(draft: &WorkflowDraft, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("dates"),
        revision: draft.editor().document().revision(),
        node_id: id("parts"),
        binding: Binding::Field {
            action: "date.components".into(),
            version: 1,
            change,
        },
    }
}

#[test]
fn v37_exact_date_actions_reopen_and_edit_a_proven_reference_with_one_undo() {
    let mut draft = draft(vec![]).unwrap();
    insert(&mut draft, "earlier", None, producer());
    insert(
        &mut draft,
        "parts",
        Some("earlier"),
        components(reference("first")),
    );
    insert(
        &mut draft,
        "difference",
        Some("parts"),
        action(
            "date.difference",
            bindings(
                &[
                    ("left", reference("date_in")),
                    ("right", reference("first")),
                ],
                &[("days", "delta")],
            ),
        ),
    );
    insert(
        &mut draft,
        "weekday_step",
        Some("difference"),
        action(
            "date.weekday",
            bindings(&[("value", civil("2000-02-29"))], &[("day", "weekday")]),
        ),
    );
    insert(
        &mut draft,
        "compare_step",
        Some("weekday_step"),
        action(
            "date.compare",
            bindings(
                &[
                    ("left", reference("first")),
                    ("right", civil("2024-02-29")),
                    ("operator", Input::Text("le".into())),
                ],
                &[("result", "matches")],
            ),
        ),
    );
    let before = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(mut reopened) = decode(&before).unwrap() else {
        panic!("V37 edits must reopen exact")
    };
    assert_eq!(reopened.to_bytes().unwrap(), before);
    assert_eq!(reopened.editor().undo_depth(), 0);

    let apply = set_component(
        &reopened,
        Change::Input {
            key: "value".into(),
            value: Some(reference("date_in")),
        },
    );
    reopened.dispatch(apply).unwrap();
    let after = reopened.to_bytes().unwrap();
    let mut expected: serde_json::Value = serde_json::from_slice(&before).unwrap();
    let actual: serde_json::Value = serde_json::from_slice(&after).unwrap();
    expected["revision"] = actual["revision"].clone();
    expected["body"][1]["inputs"]["value"] = serde_json::json!({"kind":"variable","id":"date_in"});
    assert_eq!(actual, expected);
    assert_eq!(reopened.editor().undo_depth(), 1);
    reopened.dispatch(Command::Undo).unwrap();
    let mut undone: serde_json::Value =
        serde_json::from_slice(&reopened.to_bytes().unwrap()).unwrap();
    let original: serde_json::Value = serde_json::from_slice(&before).unwrap();
    undone["revision"] = original["revision"].clone();
    assert_eq!(undone, original);
    assert_eq!(reopened.editor().undo_depth(), 0);
}

#[test]
fn v37_date_authoring_refuses_unwritten_forward_wrong_type_and_duplicate_outputs_atomically() {
    assert!(draft(vec![
        node("parts", components(reference("first"))),
        node("earlier", producer())
    ])
    .is_err());
    assert!(draft(vec![node("parts", components(reference("unwritten")))]).is_err());
    assert!(draft(vec![node("parts", components(reference("delta")))]).is_err());
    let branch = Node::If {
        id: id("conditional"),
        condition: true,
        then_body: vec![node("earlier", producer())],
        else_body: vec![],
    };
    assert!(draft(vec![branch, node("parts", components(reference("first")))]).is_err());

    let mut draft = draft(vec![
        node("earlier", producer()),
        node("parts", components(reference("first"))),
    ])
    .unwrap();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let duplicate = set_component(
        &draft,
        Change::Output {
            key: "day".into(),
            value: Some(id("month")),
        },
    );
    let missing = set_component(
        &draft,
        Change::Input {
            key: "value".into(),
            value: Some(reference("unwritten")),
        },
    );
    let move_earlier = Command::MoveAction {
        slot: slot(&draft, Some("parts"), None),
        node_id: id("earlier"),
    };
    for command in [duplicate, missing, move_earlier] {
        assert!(draft.dispatch(command).is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}
