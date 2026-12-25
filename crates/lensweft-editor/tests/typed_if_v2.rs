//! Inert canonical wire and transaction tests. No file actions are executed.
use lensweft_editor::workflow::{
    decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError,
};
use lensweft_editor::{
    Binding, Branch, BranchStep, Command, EditError, Id, IfV2Condition, IfV2Target, InsertionSlot,
    Node,
};
use serde_json::{json, Value};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn literal(value: bool) -> Value {
    json!({"kind":"literal","value":{"type":"Boolean","value":value}})
}

fn reference(id: &str) -> Value {
    json!({"kind":"variable","id":id})
}

fn legacy(id: &str, then_body: Vec<Value>, else_body: Vec<Value>) -> Value {
    json!({"kind":"if","id":id,"condition":literal(false),"then":then_body,"else":else_body})
}

fn typed(id: &str, condition: Value) -> Value {
    json!({"kind":"if","version":2,"id":id,"condition":condition,"then":[],"else":[]})
}

fn producer(id: &str, destination: &str) -> Value {
    json!({"kind":"action","id":id,"action":"file.exists","version":1,
      "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"opaque-fixture"}}},
      "outputs":{"exists":destination}})
}

fn wire(body: Vec<Value>) -> Value {
    json!({
        "schema_version":1, "workflow_id":"typed_if", "name":"Synthetic typed If",
        "revision":1, "layout":{"positions":{}}, "resources":[], "subflows":[],
        "variables":[
            {"id":"input_flag","name":"Boolean source","type":"Boolean","scope":"input"},
            {"id":"result","name":"Boolean destination","type":"Boolean","scope":"output"},
            {"id":"local_flag","name":"Local flag","type":"Boolean","scope":"local"},
            {"id":"text","name":"Text only","type":"Text","scope":"input"}
        ],
        "body":body
    })
}

fn editable(wire: &Value) -> WorkflowDraft {
    let bytes = serde_json::to_vec(wire).unwrap();
    let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
        panic!("exact If wire should be editable")
    };
    draft
}

fn readonly(wire: &Value) {
    let bytes = serde_json::to_vec(wire).unwrap();
    let OpenedWorkflow::ReadOnly(draft) = decode(&bytes).unwrap() else {
        panic!("unsupported If must not be editable")
    };
    assert_eq!(draft.original_bytes(), bytes);
}

fn refuse_wire(wire: &Value) {
    let bytes = serde_json::to_vec(wire).unwrap();
    match decode(&bytes) {
        Ok(OpenedWorkflow::ReadOnly(draft)) => assert_eq!(draft.original_bytes(), bytes),
        Err(WorkflowError::Invalid(_)) => (),
        _ => panic!("noncanonical If condition must not be editable"),
    }
}

fn current(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

#[test]
fn typed_if_preserves_legacy_wire_and_exact_tagged_false_or_reference() {
    let wire = wire(vec![
        legacy("legacy", vec![], vec![]),
        typed("literal", literal(false)),
        typed("referenced", reference("input_flag")),
    ]);
    let draft = editable(&wire);
    assert_eq!(current(&draft), wire);
    let document = draft.editor().document();
    assert!(matches!(
        &document.body()[0],
        Node::If {
            condition: false,
            ..
        }
    ));
    assert!(matches!(
        &document.body()[1],
        Node::IfV2 {
            condition: IfV2Condition::Literal(false),
            ..
        }
    ));
    assert!(
        matches!(&document.body()[2], Node::IfV2 { condition: IfV2Condition::Variable(source), .. } if source == &id("input_flag"))
    );
    assert_eq!(editable(&current(&draft)).editor().document(), document);
}

#[test]
fn typed_if_refuses_wrong_versions_types_coercions_and_extra_keys() {
    for condition in [
        json!(false),
        json!("false"),
        json!(0),
        Value::Null,
        json!({"kind":"literal","value":{"type":"Boolean","value":"false"}}),
        json!({"kind":"literal","value":{"type":"Integer","value":0}}),
        json!({"kind":"literal","value":{"type":"Boolean","value":false,"extra":0}}),
        json!({"kind":"variable","id":"input_flag","extra":false}),
        json!({"kind":"variable","id":false}),
    ] {
        refuse_wire(&wire(vec![typed("typed", condition)]));
    }
    for version in [json!(1), json!(3), json!("2"), json!(2.0), Value::Null] {
        let mut node = typed("typed", literal(false));
        node["version"] = version;
        refuse_wire(&wire(vec![node]));
    }
    let mut unversioned = legacy("legacy", vec![], vec![]);
    unversioned["condition"] = reference("input_flag");
    readonly(&wire(vec![unversioned]));
    let duplicate = r#"{"schema_version":1,"workflow_id":"dup","name":"duplicate","revision":1,"layout":{"positions":{}},"resources":[],"subflows":[],"variables":[],"body":[{"kind":"if","version":2,"id":"c","condition":{"kind":"literal","value":{"type":"Boolean","value":true,"value":false}},"then":[],"else":[]}]}"#;
    assert!(matches!(
        decode(duplicate.as_bytes()),
        Err(WorkflowError::Invalid(_))
    ));
}

#[test]
fn typed_if_requires_prior_boolean_fact_in_both_arms_and_at_exact_slot() {
    let both = wire(vec![
        legacy(
            "split",
            vec![producer("left", "result")],
            vec![producer("right", "result")],
        ),
        typed("use_result", reference("result")),
    ]);
    let draft = editable(&both);
    let workflow = id("typed_if");
    let node = id("use_result");
    assert_eq!(
        draft
            .editor()
            .if_v2_sources(IfV2Target::Saved {
                workflow: &workflow,
                revision: 1,
                node: &node
            })
            .unwrap(),
        vec![&id("input_flag"), &id("result")]
    );
    let slot = InsertionSlot {
        workflow,
        revision: 1,
        scope: vec![],
        left: None,
        right: Some(id("split")),
    };
    assert_eq!(
        draft
            .editor()
            .if_v2_sources(IfV2Target::Insert(&slot))
            .unwrap(),
        vec![&id("input_flag")]
    );

    // The untaken arm must also be valid; a literal false cannot excuse it.
    for body in [
        vec![
            legacy("split", vec![producer("left", "result")], vec![]),
            typed("consumer", reference("result")),
        ],
        vec![legacy(
            "split",
            vec![typed("early", reference("result"))],
            vec![producer("later", "result")],
        )],
        vec![
            typed("consumer", reference("result")),
            producer("later", "result"),
        ],
        vec![typed("consumer", reference("local_flag"))],
        vec![typed("consumer", reference("unknown"))],
        vec![typed("consumer", reference("text"))],
    ] {
        readonly(&wire(body));
    }
    let mut self_ref = wire(vec![typed("input_flag", reference("input_flag"))]);
    readonly(&self_ref);
    self_ref["body"][0]["condition"] = reference("input_flag");
    self_ref["body"][0]["id"] = json!("another_node");
    editable(&self_ref);
    editable(&wire(vec![
        producer("prior", "local_flag"),
        typed("local_use", reference("local_flag")),
    ]));
    editable(&wire(vec![legacy(
        "outer",
        vec![
            producer("prior", "result"),
            typed("same_arm", reference("result")),
        ],
        vec![],
    )]));
}

#[test]
fn typed_if_edits_are_pinned_atomic_and_undoable_without_legacy_migration() {
    let original = wire(vec![legacy("old", vec![], vec![])]);
    let mut draft = editable(&original);
    let root = draft.editor().history_state();
    let slot = InsertionSlot {
        workflow: id("typed_if"),
        revision: 1,
        scope: vec![],
        left: Some(id("old")),
        right: None,
    };
    let insert = |condition| Command::InsertIfV2 {
        slot: slot.clone(),
        node_id: id("new"),
        condition,
    };
    assert_eq!(
        draft.dispatch(insert(IfV2Condition::Variable(id("result")))),
        Err(EditError::InvalidScope)
    );
    assert_eq!(current(&draft), original);
    assert_eq!(draft.editor().history_state(), root);

    draft
        .dispatch(insert(IfV2Condition::Literal(false)))
        .unwrap();
    let inserted = current(&draft);
    assert_eq!(inserted["body"][0], original["body"][0]);
    assert_eq!(inserted["body"][1], typed("new", literal(false)));
    let before = draft.to_bytes().unwrap();
    let first = draft.editor().history_state();
    let edit = |node: &str, revision, binding| Command::SetBinding {
        workflow: id("typed_if"),
        revision,
        node_id: id(node),
        binding,
    };
    for (command, error) in [
        (
            edit(
                "new",
                1,
                Binding::ConditionV2(IfV2Condition::Variable(id("input_flag"))),
            ),
            EditError::StaleRevision {
                expected: 1,
                actual: 2,
            },
        ),
        (
            edit(
                "new",
                2,
                Binding::ConditionV2(IfV2Condition::Variable(id("text"))),
            ),
            EditError::InvalidScope,
        ),
        (
            edit("old", 2, Binding::ConditionV2(IfV2Condition::Literal(true))),
            EditError::InvalidBinding,
        ),
        (
            edit("new", 2, Binding::Condition(true)),
            EditError::InvalidBinding,
        ),
    ] {
        assert_eq!(
            draft.dispatch_with_diagnostic(command),
            Err(DraftEditError::Edit(error))
        );
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), first);
        assert_eq!(draft.editor().undo_depth(), 1);
    }
    draft
        .dispatch(edit(
            "new",
            2,
            Binding::ConditionV2(IfV2Condition::Variable(id("input_flag"))),
        ))
        .unwrap();
    assert_eq!(
        current(&draft)["body"][1],
        typed("new", reference("input_flag"))
    );
    assert_eq!(draft.editor().undo_depth(), 2);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(current(&draft)["body"][1], typed("new", literal(false)));
    assert_eq!(draft.editor().history_state(), first);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(current(&draft)["body"], original["body"]);
    assert_eq!(draft.editor().history_state(), root);
}

#[test]
fn typed_if_rechecks_upstream_edits_without_publishing_broken_wire() {
    let mut fork = typed("fork", literal(true));
    fork["then"] = json!([producer("left", "result")]);
    fork["else"] = json!([producer("right", "result")]);
    let mut draft = editable(&wire(vec![fork, typed("consumer", reference("result"))]));
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch(Command::DeleteAction {
            workflow: id("typed_if"),
            revision: 1,
            scope: vec![BranchStep {
                parent: id("fork"),
                branch: Branch::Else
            }],
            node_id: id("right"),
        }),
        Err(EditError::InvalidScope)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn typed_if_does_not_offer_or_commit_a_blank_file_exists_output() {
    let blank_path = json!({"kind":"literal","value":{"type":"FilePath","value":" \t "}});
    let mut blank_producer = producer("check", "result");
    blank_producer["inputs"]["path"] = blank_path.clone();
    let legacy_only = wire(vec![blank_producer.clone(), legacy("old", vec![], vec![])]);
    assert_eq!(current(&editable(&legacy_only)), legacy_only);

    let mut draft = editable(&wire(vec![
        blank_producer.clone(),
        typed("typed", literal(false)),
    ]));
    let workflow = id("typed_if");
    let node = id("typed");
    let target = IfV2Target::Saved {
        workflow: &workflow,
        revision: 1,
        node: &node,
    };
    assert_eq!(
        draft.editor().if_v2_sources(target).unwrap(),
        vec![&id("input_flag")]
    );
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch_with_diagnostic(Command::SetBinding {
            workflow: workflow.clone(),
            revision: 1,
            node_id: node.clone(),
            binding: Binding::ConditionV2(IfV2Condition::Variable(id("result"))),
        }),
        Err(DraftEditError::Edit(EditError::InvalidScope))
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(current(&draft)["body"][0]["inputs"]["path"], blank_path);
    readonly(&wire(vec![
        blank_producer,
        typed("typed", reference("result")),
    ]));

    for value in [
        json!({"kind":"literal","value":{"type":"FilePath","value":"  opaque-fixture  "}}),
        reference("path_input"),
    ] {
        let mut source = producer("check", "result");
        source["inputs"]["path"] = value.clone();
        let mut positive = wire(vec![source, typed("typed", reference("result"))]);
        positive["variables"].as_array_mut().unwrap().push(json!({
            "id":"path_input","name":"Existing path reference","type":"FilePath","scope":"input"
        }));
        let draft = editable(&positive);
        assert_eq!(current(&draft), positive);
        assert_eq!(
            draft.editor().if_v2_sources(target).unwrap(),
            vec![&id("input_flag"), &id("result")]
        );
    }
}

#[test]
fn an_if_goes_into_the_branch_of_another_if_and_one_undo_takes_it_out() {
    let mut fork = typed("fork", literal(true));
    fork["then"] = json!([producer("made", "result")]);
    let original = wire(vec![fork]);
    let mut draft = editable(&original);
    let slot = InsertionSlot {
        workflow: id("typed_if"),
        revision: 1,
        scope: vec![BranchStep {
            parent: id("fork"),
            branch: Branch::Then,
        }],
        left: Some(id("made")),
        right: None,
    };
    // The value that the step before it in the branch makes is on offer.
    assert_eq!(
        draft
            .editor()
            .if_v2_sources(IfV2Target::Insert(&slot))
            .unwrap(),
        vec![&id("input_flag"), &id("result")]
    );
    draft
        .dispatch(Command::InsertIfV2 {
            slot,
            node_id: id("inner"),
            condition: IfV2Condition::Variable(id("result")),
        })
        .unwrap();
    let inner = &current(&draft)["body"][0]["then"][1];
    assert_eq!(inner["id"], "inner");
    assert_eq!(inner["condition"], reference("result"));
    assert_eq!(draft.editor().undo_depth(), 1);
    // What is written opens again as a workflow that can be edited.
    assert_eq!(current(&editable(&current(&draft))), current(&draft));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(current(&draft)["body"], original["body"]);
}
