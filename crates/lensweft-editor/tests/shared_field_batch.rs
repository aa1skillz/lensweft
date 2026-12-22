//! R4 real shared directed field authoring; no external data or runtime.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Change, Command, DirectedFieldRole, EditError, EditorSession, FieldEdit, Id,
    Input, Node, Scalar, Scope, Variable, WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn var(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: "Shared caption".into(),
        ty,
        scope,
    }
}

fn replace(node: &str, find: &str, out: &str) -> Node {
    Node::Action {
        id: id(node),
        action: Action::catalog(
            "text.replace",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Text("  source  ".into())),
                    ("from".into(), Input::Text(find.into())),
                    ("to".into(), Input::Text("".into())),
                ]
                .into(),
                outputs: [("text".into(), id(out))].into(),
            },
        )
        .unwrap(),
    }
}
fn trim(node: &str, out: &str) -> Node {
    Node::Action {
        id: id(node),
        action: Action::catalog(
            "text.trim",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text(" source ".into()))].into(),
                outputs: [("text".into(), id(out))].into(),
            },
        )
        .unwrap(),
    }
}
fn draft(body: Vec<Node>) -> WorkflowDraft {
    WorkflowDraft::new(
        "Shared field",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("workflow"),
                9,
                body,
                vec![
                    var("first_out", Scalar::Text, Scope::Local),
                    var("second_out", Scalar::Text, Scope::Output),
                    var("prior", Scalar::Text, Scope::Local),
                    var("wrong", Scalar::Boolean, Scope::Input),
                    var("input", Scalar::Text, Scope::Input),
                ],
            )
            .unwrap(),
        ),
    )
}

fn edits(value: Input) -> Vec<FieldEdit> {
    ["first", "second"]
        .into_iter()
        .map(|node| FieldEdit {
            node_id: id(node),
            action: "text.replace".into(),
            version: 1,
            role: DirectedFieldRole::Input,
            change: Change::Input {
                key: "from".into(),
                value: Some(value.clone()),
            },
        })
        .collect()
}
fn command(draft: &WorkflowDraft, edits: Vec<FieldEdit>) -> Command {
    let doc = draft.editor().document();
    Command::EditFields {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        edits,
    }
}
fn state(draft: &WorkflowDraft) -> (Vec<u8>, lensweft_editor::HistoryStateId, usize) {
    (
        draft.to_bytes().unwrap(),
        draft.editor().history_state(),
        draft.editor().undo_depth(),
    )
}
fn graph(draft: &WorkflowDraft) -> serde_json::Value {
    let mut wire: serde_json::Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    wire.as_object_mut().unwrap().remove("revision");
    wire
}

#[test]
fn shared_replace_field_commits_one_undo_and_exact_reopen() {
    let mut d = draft(vec![
        replace("first", "old1", "first_out"),
        replace("second", "old2", "second_out"),
    ]);
    let original = graph(&d);
    let request = command(&d, edits(Input::Text("  Bắc  ".into())));
    d.dispatch(request).unwrap();
    let after = d.editor().document().revision();
    assert_eq!(after, 10);
    assert_eq!(d.editor().undo_depth(), 1);
    let wire = graph(&d);
    for node in wire["body"].as_array().unwrap() {
        assert_eq!(node["inputs"]["from"]["value"]["value"], "  Bắc  ");
        assert_eq!(node["inputs"]["text"]["value"]["value"], "  source  ");
        assert_eq!(node["inputs"]["to"]["value"]["value"], "");
    }
    let unchanged = state(&d);
    d.dispatch(command(&d, edits(Input::Text("  Bắc  ".into()))))
        .unwrap();
    assert_eq!(state(&d), unchanged);
    let OpenedWorkflow::Editable(reopened) = decode(&unchanged.0).unwrap() else {
        panic!("ordinary exact cold open");
    };
    assert_eq!(reopened.to_bytes().unwrap(), unchanged.0);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&d), original);
    assert_eq!(d.editor().undo_depth(), 0);
}

#[test]
fn shared_field_refuses_duplicate_mixed_role_stale_and_wrong_type_without_partial_write() {
    let mut d = draft(vec![
        replace("first", "old1", "first_out"),
        replace("second", "old2", "second_out"),
    ]);
    let initial = state(&d);
    let sample = edits(Input::Text("new".into()));
    let mut duplicate = sample.clone();
    duplicate[1].node_id = duplicate[0].node_id.clone();
    let mut wrong_role = sample.clone();
    wrong_role[1].role = DirectedFieldRole::Output;
    let mut wrong_version = sample.clone();
    wrong_version[1].version = 999;
    let mut wrong_action = sample.clone();
    wrong_action[1].action = "text.trim".into();
    let mut wrong_node = sample.clone();
    wrong_node[1].node_id = id("absent");
    let mut wrong_key = sample.clone();
    wrong_key[1].change = Change::Input {
        key: "text".into(),
        value: Some(Input::Text("new".into())),
    };
    for request in [
        duplicate,
        wrong_role,
        wrong_version,
        wrong_action,
        wrong_node,
        wrong_key,
        edits(Input::Variable(id("wrong"))),
    ] {
        assert!(d.dispatch(command(&d, request)).is_err());
        assert_eq!(state(&d), initial);
    }
    let invalid = Command::EditFields {
        workflow: id("workflow"),
        revision: 8,
        edits: sample,
    };
    assert!(matches!(
        d.dispatch(invalid),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(state(&d), initial);
}

#[test]
fn shared_reference_must_be_available_before_every_selected_step_on_all_paths() {
    let mut good = draft(vec![
        trim("producer", "prior"),
        replace("first", "x", "first_out"),
        replace("second", "y", "second_out"),
    ]);
    good.dispatch(command(&good, edits(Input::Variable(id("prior")))))
        .unwrap();
    assert_eq!(good.editor().undo_depth(), 1);
    let cases = [
        vec![
            replace("first", "x", "first_out"),
            trim("producer", "prior"),
            replace("second", "y", "second_out"),
        ],
        vec![
            trim("producer", "prior"),
            replace("first", "x", "first_out"),
            replace("second", "y", "prior"),
        ],
        vec![
            Node::If {
                id: id("branch"),
                condition: true,
                then_body: vec![trim("producer", "prior")],
                else_body: vec![],
            },
            replace("first", "x", "first_out"),
            replace("second", "y", "second_out"),
        ],
    ];
    for body in cases {
        let mut d = draft(body);
        let initial = state(&d);
        assert!(d
            .dispatch(command(&d, edits(Input::Variable(id("prior")))))
            .is_err());
        assert_eq!(state(&d), initial);
    }
}

#[test]
fn shared_edit_wire_limit_is_checked_on_the_whole_batch_before_publication() {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES};
    let initial = draft(vec![
        replace("first", "x", "first_out"),
        replace("second", "y", "second_out"),
    ]);
    let mut raw: serde_json::Value = serde_json::from_slice(&initial.to_bytes().unwrap()).unwrap();
    let len = serde_json::to_vec(&raw).unwrap().len();
    let name = raw["name"].as_str().unwrap().to_owned();
    // Room for one step's 7-byte increase plus revision digit, not both.
    // The canonical encoder includes a final newline.
    raw["name"] = serde_json::json!(name + &"p".repeat(MAX_WORKFLOW_BYTES - len - 10));
    let bytes = serde_json::to_vec(&raw).unwrap();
    let OpenedWorkflow::Editable(mut d) = decode(&bytes).unwrap() else {
        panic!("bounded exact fixture");
    };
    let initial = state(&d);
    assert_eq!(initial.0.len(), MAX_WORKFLOW_BYTES - 9);
    let OpenedWorkflow::Editable(mut single) = decode(&initial.0).unwrap() else {
        panic!("same limit fixture")
    };
    let doc = single.editor().document();
    single
        .dispatch(Command::SetBinding {
            workflow: doc.id().clone(),
            revision: doc.revision(),
            node_id: id("first"),
            binding: lensweft_editor::Binding::Field {
                action: "text.replace".into(),
                version: 1,
                change: Change::Input {
                    key: "from".into(),
                    value: Some(Input::Text("12345678".into())),
                },
            },
        })
        .unwrap();
    assert!(single.to_bytes().unwrap().len() <= MAX_WORKFLOW_BYTES);
    assert_eq!(
        d.dispatch_with_diagnostic(command(&d, edits(Input::Text("12345678".into())))),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(state(&d), initial);
}

#[test]
fn shared_field_distinguishes_same_key_input_and_output_and_requires_persisted_draft() {
    let mut d = draft(vec![
        replace("first", "x", "first_out"),
        replace("second", "y", "second_out"),
    ]);
    let original = graph(&d);
    let original_doc = d.editor().document().clone();
    let request = ["first", "second"]
        .into_iter()
        .map(|node| FieldEdit {
            node_id: id(node),
            action: "text.replace".into(),
            version: 1,
            role: DirectedFieldRole::Output,
            change: Change::Output {
                key: "text".into(),
                value: Some(id("prior")),
            },
        })
        .collect::<Vec<_>>();
    let mut headless = EditorSession::new(original_doc);
    assert!(headless.dispatch(command(&d, request.clone())).is_err());
    let mut mismatched = request.clone();
    for edit in &mut mismatched {
        edit.role = DirectedFieldRole::Input;
    }
    assert!(d.dispatch(command(&d, mismatched)).is_err());
    assert_eq!(graph(&d), original);
    d.dispatch(command(&d, request)).unwrap();
    let wire = graph(&d);
    for node in wire["body"].as_array().unwrap() {
        assert_eq!(node["inputs"]["text"]["value"]["value"], "  source  ");
        assert_eq!(node["outputs"]["text"], "prior");
    }
    assert_eq!(d.editor().undo_depth(), 1);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&d), original);
}
