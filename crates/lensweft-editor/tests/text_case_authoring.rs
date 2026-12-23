//! Canonical V36 Case authoring only: exact Text references and pending
//! authorable output. No workflow execution or new Integer declarations.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    Input, InsertionSlot, PriorTextTarget, Scalar, Scope, Variable, WorkflowDocument,
};
use std::collections::BTreeMap;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn var(s: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: s.into(),
        ty,
        scope,
    }
}
fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Case authoring",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                1,
                vec![],
                vec![
                    var("input", Scalar::Text, Scope::Input),
                    var("trimmed", Scalar::Text, Scope::Local),
                    var("cased", Scalar::Text, Scope::Output),
                    var("result", Scalar::Text, Scope::Output),
                    var("wrong", Scalar::Boolean, Scope::Output),
                    var("future", Scalar::Text, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    )
}
fn action(action: &str, inputs: BTreeMap<String, Input>, out: &str) -> Result<Action, EditError> {
    Action::catalog(
        action,
        1,
        Bindings {
            inputs,
            outputs: [("text".into(), id(out))].into(),
        },
    )
}
fn case(source: Input, mode: Input, out: &str) -> Result<Action, EditError> {
    action(
        "text.case",
        [("text".into(), source), ("mode".into(), mode)].into(),
        out,
    )
}
fn insert(
    d: &mut WorkflowDraft,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    node: &str,
    action: Action,
) -> Result<(), EditError> {
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            scope,
            left: left.map(id),
            right: None,
        },
        node_id: id(node),
        action,
    })
}
fn field(d: &WorkflowDraft, value: Input) -> Command {
    Command::SetBinding {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id("case"),
        binding: Binding::Field {
            action: "text.case".into(),
            version: 1,
            change: Change::Input {
                key: "mode".into(),
                value: Some(value),
            },
        },
    }
}

#[test]
fn real_authored_trim_case_replace_reopens_and_edits_one_undo() {
    let mut d = draft();
    insert(
        &mut d,
        vec![],
        None,
        "trim",
        action(
            "text.trim",
            [("text".into(), Input::Variable(id("input")))].into(),
            "trimmed",
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        vec![],
        Some("trim"),
        "case",
        case(
            Input::Variable(id("trimmed")),
            Input::Text("upper".into()),
            "cased",
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        vec![],
        Some("case"),
        "replace",
        action(
            "text.replace",
            [
                ("text".into(), Input::Variable(id("cased"))),
                ("from".into(), Input::Text("/".into())),
                ("to".into(), Input::Text("-".into())),
            ]
            .into(),
            "result",
        )
        .unwrap(),
    )
    .unwrap();
    let before = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&before).unwrap() else {
        panic!("exact wire");
    };
    assert_eq!(reopened.to_bytes().unwrap(), before);
    let [source, mode, _] = lensweft_catalog::text_transform_fields("text.case", 1).unwrap();
    let workflow = id("flow");
    let case_node = id("case");
    let target = PriorTextTarget::Saved {
        workflow: &workflow,
        revision: d.editor().document().revision(),
        node: &case_node,
    };
    assert_eq!(
        d.editor()
            .prior_produced_text_sources(target, "text.case", 1, source, None),
        Ok(vec![&id("trimmed")])
    );
    assert_eq!(
        d.editor()
            .prior_produced_text_sources(target, "text.case", 1, mode, None),
        Err(EditError::InvalidBinding)
    );
    let undo = d.editor().undo_depth();
    let invalid = field(&d, Input::Variable(id("input")));
    assert!(d.dispatch(invalid).is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    assert_eq!(d.editor().undo_depth(), undo);
    let valid = field(&d, Input::Text("lower".into()));
    d.dispatch(valid).unwrap();
    assert_eq!(d.editor().undo_depth(), undo + 1);
    let changed = d.to_bytes().unwrap();
    assert_ne!(before, changed);
    assert!(String::from_utf8_lossy(&changed).contains("lower"));
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().undo_depth(), undo);
    let original: serde_json::Value = serde_json::from_slice(&before).unwrap();
    let restored: serde_json::Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
    assert_eq!(restored["body"], original["body"]);
}

#[test]
fn exact_case_refuses_modes_alias_limits_forward_branch_and_integer_scope() {
    let literal = || Input::Text("upper".into());
    assert!(case(
        Input::Text("x".into()),
        Input::Text("UPPER".into()),
        "cased"
    )
    .is_err());
    assert!(case(Input::Text("x".repeat(8193)), literal(), "cased").is_err());
    assert!(case(Input::Variable(id("cased")), literal(), "cased").is_err());
    let mut d = draft();
    let bytes = d.to_bytes().unwrap();
    for (source, out) in [("future", "cased"), ("wrong", "cased"), ("input", "wrong")] {
        let a = case(Input::Variable(id(source)), literal(), out).unwrap_or_else(|e| {
            assert_ne!(source, out);
            panic!("context-only refusal {e:?}")
        });
        assert!(insert(&mut d, vec![], None, "case", a).is_err());
        assert_eq!(d.to_bytes().unwrap(), bytes);
        assert_eq!(d.editor().undo_depth(), 0);
    }
    let coord = InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: vec![],
        left: None,
        right: None,
    };
    d.dispatch(Command::InsertIf {
        slot: coord,
        node_id: id("if"),
        condition: true,
    })
    .unwrap();
    insert(
        &mut d,
        vec![BranchStep {
            parent: id("if"),
            branch: Branch::Then,
        }],
        None,
        "trim",
        action(
            "text.trim",
            [("text".into(), Input::Text("x".into()))].into(),
            "trimmed",
        )
        .unwrap(),
    )
    .unwrap();
    let before = d.to_bytes().unwrap();
    let depth = d.editor().undo_depth();
    assert!(insert(
        &mut d,
        vec![],
        Some("if"),
        "case",
        case(Input::Variable(id("trimmed")), literal(), "cased").unwrap()
    )
    .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    assert_eq!(d.editor().undo_depth(), depth);
    // Writable Integers now round-trip, but cannot receive Text Case output.
    let mut candidate: serde_json::Value = serde_json::from_slice(&before).unwrap();
    candidate["variables"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "id": "count", "name": "Count", "scope": "output", "type": "Integer"
        }));
    let candidate = serde_json::to_vec(&candidate).unwrap();
    let OpenedWorkflow::Editable(mut reopened) = decode(&candidate).unwrap() else {
        panic!("Integer output must be writable");
    };
    let stored = reopened.to_bytes().unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&stored).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&candidate).unwrap()
    );
    assert_eq!(
        insert(
            &mut reopened,
            vec![],
            Some("if"),
            "case",
            case(Input::Variable(id("input")), literal(), "count").unwrap()
        ),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(reopened.to_bytes().unwrap(), stored);
    // The same step into a Text output is accepted: only the type was wrong.
    insert(
        &mut reopened,
        vec![],
        Some("if"),
        "case",
        case(Input::Variable(id("input")), literal(), "cased").unwrap(),
    )
    .unwrap();
    assert_ne!(reopened.to_bytes().unwrap(), stored);
    assert!(Action::catalog("text.length", 1, Bindings::default()).is_err());
}
