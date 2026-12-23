//! Exact versioned Set v2 closed scalar contract. No Any or coercion.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Node, Scalar, Scope, Variable, WorkflowDocument, SET_VARIABLE_TEXT_MAX_BYTES,
};
use serde_json::{json, Value};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}
fn candidate(input: Input, destination: &str) -> Result<Action, EditError> {
    Action::catalog(
        "var.set",
        2,
        Bindings {
            inputs: [("value".into(), input)].into(),
            outputs: [("value".into(), id(destination))].into(),
        },
    )
}
fn declarations() -> Vec<Variable> {
    [
        ("text_in", Scalar::Text, Scope::Input),
        ("text_local", Scalar::Text, Scope::Local),
        ("text_out", Scalar::Text, Scope::Output),
        ("bool_in", Scalar::Boolean, Scope::Input),
        ("bool_local", Scalar::Boolean, Scope::Local),
        ("bool_out", Scalar::Boolean, Scope::Output),
        ("int_in", Scalar::Integer, Scope::Input),
        ("int_local", Scalar::Integer, Scope::Local),
        ("int_other", Scalar::Integer, Scope::Local),
        ("int_out", Scalar::Integer, Scope::Output),
        ("record_out", Scalar::Record, Scope::Output),
    ]
    .into_iter()
    .map(|(raw, ty, scope)| Variable {
        id: id(raw),
        name: "Same".into(),
        ty,
        scope,
    })
    .collect()
}
fn draft(nodes: Vec<Node>) -> Result<WorkflowDraft, EditError> {
    Ok(WorkflowDraft::new(
        "Set scalar",
        EditorSession::new(WorkflowDocument::with_variables(
            id("set_scalar"),
            7,
            nodes,
            declarations(),
        )?),
    ))
}
fn node(raw: &str, input: Input, dest: &str) -> Node {
    Node::Action {
        id: id(raw),
        action: candidate(input, dest).unwrap(),
    }
}
fn insert(draft: &mut WorkflowDraft, raw: &str, action: Action) -> Result<(), EditError> {
    let doc = draft.editor().document();
    let slot = InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: doc.body().last().map(|n| n.id().clone()),
        right: None,
    };
    draft.dispatch(Command::InsertAction {
        slot,
        node_id: id(raw),
        action,
    })
}
fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("exact Set v2 must reopen")
    };
    draft
}
fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

#[test]
fn exact_literals_and_workflow_inputs_roundtrip_without_coercion_and_undo() {
    for (input, target, exact) in [
        (
            Input::Text("  Việt  ".into()),
            "text_out",
            json!({"kind":"literal","value":{"type":"Text","value":"  Việt  "}}),
        ),
        (
            Input::Boolean(false),
            "bool_out",
            json!({"kind":"literal","value":{"type":"Boolean","value":false}}),
        ),
        (
            Input::Integer(i64::MIN),
            "int_out",
            json!({"kind":"literal","value":{"type":"Integer","value":i64::MIN}}),
        ),
        (
            Input::Integer(i64::MAX),
            "int_out",
            json!({"kind":"literal","value":{"type":"Integer","value":i64::MAX}}),
        ),
        (
            Input::Variable(id("text_in")),
            "text_out",
            json!({"kind":"variable","id":"text_in"}),
        ),
        (
            Input::Variable(id("bool_in")),
            "bool_out",
            json!({"kind":"variable","id":"bool_in"}),
        ),
        (
            Input::Variable(id("int_in")),
            "int_out",
            json!({"kind":"variable","id":"int_in"}),
        ),
    ] {
        let mut draft = draft(vec![]).unwrap();
        let before = draft.editor().document().clone();
        insert(&mut draft, "step", candidate(input, target).unwrap()).unwrap();
        let v = wire(&draft);
        assert_eq!(v["body"][0]["action"], "var.set");
        assert_eq!(v["body"][0]["version"], 2);
        assert_eq!(v["body"][0]["inputs"]["value"], exact);
        assert_eq!(v["body"][0]["outputs"]["value"], target);
        let saved = draft.to_bytes().unwrap();
        assert_eq!(reopen(&saved).to_bytes().unwrap(), saved);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().document().body(), before.body());
        assert_eq!(draft.editor().document().variables(), before.variables());
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}
#[test]
fn scope_type_alias_and_invalid_integer_wire_refuse_without_mutation() {
    assert!(candidate(Input::Variable(id("int_local")), "int_local").is_err());
    assert!(candidate(Input::FilePath("opaque".into()), "text_out").is_err());
    for (input, dest) in [
        (Input::Integer(1), "text_out"),
        (Input::Boolean(true), "int_out"),
        (Input::Text("1".into()), "int_out"),
        (Input::Integer(1), "int_in"),
        (Input::Text("x".into()), "record_out"),
        (Input::Variable(id("wrong")), "int_out"),
        (Input::Variable(id("bool_in")), "int_out"),
        (Input::Variable(id("int_local")), "int_out"),
    ] {
        let mut draft = draft(vec![]).unwrap();
        let before = draft.to_bytes().unwrap();
        assert!(insert(&mut draft, "step", candidate(input, dest).unwrap()).is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    let mut original = draft(vec![]).unwrap();
    insert(
        &mut original,
        "step",
        candidate(Input::Integer(1), "int_out").unwrap(),
    )
    .unwrap();
    for bad in [json!(1.5), json!("1"), json!(true)] {
        let mut value = wire(&original);
        value["body"][0]["inputs"]["value"]["value"]["value"] = bad;
        assert!(!matches!(
            decode(&serde_json::to_vec(&value).unwrap()),
            Ok(OpenedWorkflow::Editable(_))
        ));
    }
    let mut legacy = wire(&original);
    legacy["body"][0]["version"] = json!(1);
    assert!(!matches!(
        decode(&serde_json::to_vec(&legacy).unwrap()),
        Ok(OpenedWorkflow::Editable(_))
    ));
}

#[test]
fn typed_prior_producer_and_both_branches_are_required_and_atomic() {
    let produce = || node("produce", Input::Integer(-3), "int_local");
    let read = || node("read", Input::Variable(id("int_local")), "int_out");
    assert!(draft(vec![read(), produce()]).is_err(), "forward reference");
    let mut flow = draft(vec![produce(), read()]).unwrap();
    let saved = flow.to_bytes().unwrap();
    assert_eq!(reopen(&saved).to_bytes().unwrap(), saved);
    let rev = flow.editor().document().revision();
    let history = flow.editor().history_state();
    assert!(
        flow.dispatch(Command::SetBinding {
            workflow: id("set_scalar"),
            revision: rev,
            node_id: id("produce"),
            binding: Binding::Field {
                action: "var.set".into(),
                version: 2,
                change: Change::Output {
                    key: "value".into(),
                    value: Some(id("int_other"))
                }
            }
        })
        .is_err(),
        "producer edit must not strand an existing consumer"
    );
    assert_eq!(flow.to_bytes().unwrap(), saved);
    assert_eq!(flow.editor().history_state(), history);
    assert_eq!(flow.editor().undo_depth(), 0);
    let branch = |else_body| Node::If {
        id: id("conditional"),
        condition: true,
        then_body: vec![node("then", Input::Integer(1), "int_local")],
        else_body,
    };
    assert!(
        draft(vec![branch(vec![]), read()]).is_err(),
        "untaken arm cannot be ignored"
    );
    let flow = draft(vec![
        branch(vec![node("else", Input::Integer(2), "int_local")]),
        read(),
    ])
    .unwrap();
    let saved = flow.to_bytes().unwrap();
    assert_eq!(reopen(&saved).to_bytes().unwrap(), saved);
}

const OVER: EditError = EditError::TextLimit { max_bytes: 8192 };

fn saved_over_limit(text: &str) -> Vec<u8> {
    let draft = draft(vec![node("step", Input::Text("@text@".into()), "text_out")]).unwrap();
    let wire = String::from_utf8(draft.to_bytes().unwrap()).unwrap();
    assert_eq!(wire.matches("@text@").count(), 1);
    wire.replace("@text@", text).into_bytes()
}

fn change(draft: &WorkflowDraft, change: Change) -> Command {
    let doc = draft.editor().document();
    Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: id("step"),
        binding: Binding::Field {
            action: "var.set".into(),
            version: 2,
            change,
        },
    }
}

fn value(text: &str) -> Change {
    Change::Input {
        key: "value".into(),
        value: Some(Input::Text(text.into())),
    }
}

#[test]
fn a_new_text_over_the_run_limit_is_refused_with_the_limit_named() {
    assert_eq!(SET_VARIABLE_TEXT_MAX_BYTES, 8192);
    // Bytes, not characters: two bytes each.
    for (fits, over) in [
        ("x".repeat(8192), "x".repeat(8193)),
        ("é".repeat(4096), "é".repeat(4097)),
    ] {
        assert_eq!(
            candidate(Input::Text(over.clone()), "text_out").unwrap_err(),
            OVER
        );
        let mut draft = draft(vec![]).unwrap();
        let action = candidate(Input::Text(fits.clone()), "text_out").unwrap();
        insert(&mut draft, "step", action).unwrap();
        let before = draft.to_bytes().unwrap();
        let edit = change(&draft, value(&over));
        assert_eq!(draft.dispatch(edit).unwrap_err(), OVER);
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 1);
    }
}

#[test]
fn a_saved_text_over_the_run_limit_opens_without_loss_and_can_be_repaired() {
    let long = "x".repeat(8193);
    let wire = saved_over_limit(&long);
    let mut draft = reopen(&wire);
    assert_eq!(draft.to_bytes().unwrap(), wire);

    // Another field of the same step can change around the stored text.
    let edit = change(
        &draft,
        Change::Output {
            key: "value".into(),
            value: Some(id("text_local")),
        },
    );
    draft.dispatch(edit).unwrap();
    let moved = self::wire(&draft);
    assert_eq!(moved["body"][0]["inputs"]["value"]["value"]["value"], long);
    assert_eq!(moved["body"][0]["outputs"]["value"], "text_local");

    // Different over-limit text, and a copy of the stored step, are new literals.
    let other = change(&draft, value(&"y".repeat(8193)));
    assert_eq!(draft.dispatch(other).unwrap_err(), OVER);
    let Node::Action { action, .. } = &draft.editor().document().body()[0] else {
        panic!("one saved action")
    };
    let copy = action.clone();
    assert_eq!(insert(&mut draft, "copy", copy).unwrap_err(), OVER);

    let shorter = change(&draft, value("short"));
    draft.dispatch(shorter).unwrap();
    assert_eq!(
        self::wire(&draft)["body"][0]["inputs"]["value"]["value"]["value"],
        "short"
    );
}
