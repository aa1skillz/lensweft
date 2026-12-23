//! V35: prove real directed typed scalar propagation in one authored workflow.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Node, PriorTextTarget,
    Scalar, Scope, Variable, WorkflowDocument,
};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}
fn action(identity: &str, version: u32, fields: &[(&str, Input)], key: &str, out: &str) -> Action {
    Action::catalog(
        identity,
        version,
        Bindings {
            inputs: fields
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
            outputs: [(key.to_owned(), id(out))].into(),
        },
    )
    .unwrap()
}
fn set(value: Input, out: &str) -> Action {
    action("var.set", 2, &[("value", value)], "value", out)
}
fn reference(raw: &str) -> Input {
    Input::Variable(id(raw))
}
fn node(raw: &str, action: Action) -> Node {
    Node::Action {
        id: id(raw),
        action,
    }
}
fn declarations() -> Vec<Variable> {
    [
        ("n", Scalar::Integer, Scope::Local),
        ("sum", Scalar::Integer, Scope::Output),
        ("later", Scalar::Integer, Scope::Local),
        ("unused", Scalar::Integer, Scope::Local),
        ("truth", Scalar::Boolean, Scope::Local),
        ("final", Scalar::Boolean, Scope::Output),
        ("text", Scalar::Text, Scope::Local),
        ("other", Scalar::Text, Scope::Output),
    ]
    .into_iter()
    .map(|(raw, ty, scope)| Variable {
        id: id(raw),
        name: "same caption".into(),
        ty,
        scope,
    })
    .collect()
}
fn flow(body: Vec<Node>) -> Result<WorkflowDraft, lensweft_editor::EditError> {
    Ok(WorkflowDraft::new(
        "typed flow",
        EditorSession::new(WorkflowDocument::with_variables(
            id("flow"),
            7,
            body,
            declarations(),
        )?),
    ))
}
fn slot(draft: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    let doc = draft.editor().document();
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}
fn insert(draft: &mut WorkflowDraft, name: &str, after: Option<&str>, action: Action) {
    draft
        .dispatch(Command::InsertAction {
            slot: slot(draft, after, None),
            node_id: id(name),
            action,
        })
        .unwrap();
}
fn compare(left: Input) -> Action {
    action(
        "number.compare",
        1,
        &[
            ("left", left),
            ("right", Input::Integer(7)),
            ("operator", Input::Text("eq".into())),
        ],
        "result",
        "truth",
    )
}

#[test]
fn integer_to_compare_to_boolean_set_uses_actual_insert_picker_and_roundtrip() {
    let mut draft = flow(vec![]).unwrap();
    insert(&mut draft, "produce", None, set(Input::Integer(4), "n"));
    insert(
        &mut draft,
        "add",
        Some("produce"),
        action(
            "number.add",
            1,
            &[("left", reference("n")), ("right", Input::Integer(3))],
            "result",
            "sum",
        ),
    );
    let coordinate = slot(&draft, Some("add"), None);
    let dest = id("unused");
    assert_eq!(
        draft
            .editor()
            .prior_produced_scalar_sources(
                PriorTextTarget::Insert(&coordinate),
                Scalar::Integer,
                &dest
            )
            .unwrap(),
        vec![&id("n"), &id("sum")]
    );
    insert(
        &mut draft,
        "compare",
        Some("add"),
        compare(reference("sum")),
    );
    let coordinate = slot(&draft, Some("compare"), None);
    let dest = id("final");
    assert_eq!(
        draft
            .editor()
            .prior_produced_scalar_sources(
                PriorTextTarget::Insert(&coordinate),
                Scalar::Boolean,
                &dest
            )
            .unwrap(),
        vec![&id("truth")]
    );
    insert(
        &mut draft,
        "consume",
        Some("compare"),
        set(reference("truth"), "final"),
    );
    let before = draft.to_bytes().unwrap();
    let doc = draft.editor().document();
    let consumer = id("consume");
    assert_eq!(
        draft
            .editor()
            .prior_produced_scalar_sources(
                PriorTextTarget::Saved {
                    workflow: doc.id(),
                    revision: doc.revision(),
                    node: &consumer
                },
                Scalar::Boolean,
                &dest
            )
            .unwrap(),
        vec![&id("truth")]
    );
    let OpenedWorkflow::Editable(reopened) = decode(&before).unwrap() else {
        panic!("exact typed workflow did not reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 4);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body().len(), 3);
}

#[test]
fn invalid_forward_wrong_type_branch_and_reorder_do_not_mutate() {
    let produce = || node("producer", set(Input::Integer(7), "n"));
    let consume = || node("compare", compare(reference("n")));
    assert!(flow(vec![consume(), produce()]).is_err());
    assert!(flow(vec![node("wrong", compare(reference("text")))]).is_err());
    let branch = |otherwise| Node::If {
        id: id("if"),
        condition: true,
        then_body: vec![produce()],
        else_body: otherwise,
    };
    assert!(flow(vec![branch(vec![]), consume()]).is_err());
    assert!(flow(vec![
        branch(vec![node("else", set(Input::Integer(8), "n"))]),
        consume()
    ])
    .is_ok());
    let mut draft = flow(vec![produce(), consume()]).unwrap();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert!(draft
        .dispatch(Command::MoveAction {
            slot: slot(&draft, Some("compare"), None),
            node_id: id("producer")
        })
        .is_err());
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    let stale = InsertionSlot {
        revision: 0,
        ..slot(&draft, Some("compare"), None)
    };
    assert!(draft
        .editor()
        .prior_produced_scalar_sources(
            PriorTextTarget::Insert(&stale),
            Scalar::Integer,
            &id("unused")
        )
        .is_err());
    assert!(draft
        .editor()
        .prior_produced_scalar_sources(
            PriorTextTarget::Insert(&slot(&draft, Some("compare"), None)),
            Scalar::Text,
            &id("unused")
        )
        .is_err());
}

#[test]
fn text_compare_boolean_proof_does_not_reinterpret_set_v1() {
    let mut draft = flow(vec![]).unwrap();
    insert(
        &mut draft,
        "legacy",
        None,
        action(
            "var.set",
            1,
            &[("value", Input::Text("  Việt  ".into()))],
            "value",
            "text",
        ),
    );
    insert(
        &mut draft,
        "compare",
        Some("legacy"),
        action(
            "text.compare",
            1,
            &[
                ("left", reference("text")),
                ("right", Input::Text("  Việt  ".into())),
                ("operator", Input::Text("eq".into())),
            ],
            "result",
            "truth",
        ),
    );
    insert(
        &mut draft,
        "not",
        Some("compare"),
        action(
            "boolean.not",
            1,
            &[("value", reference("truth"))],
            "result",
            "final",
        ),
    );
    assert!(Action::catalog(
        "var.set",
        1,
        Bindings {
            inputs: [("value".into(), reference("text"))].into(),
            outputs: [("value".into(), id("other"))].into()
        }
    )
    .is_err());
    let wire = serde_json::from_slice::<serde_json::Value>(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(wire["body"][0]["version"], 1);
    assert_eq!(
        wire["body"][0]["inputs"]["value"]["value"]["value"],
        "  Việt  "
    );
}

fn canonical_field(action: &str, key: &str) -> &'static lensweft_catalog::Field {
    let entry = lensweft_catalog::resolve(action, Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(descriptor) = &entry.kind else {
        panic!("exact action")
    };
    descriptor
        .fields
        .iter()
        .find(|field| field.key == key)
        .unwrap()
}

#[test]
fn fixed_scalar_picker_reuses_the_exact_branch_and_saved_coordinate() {
    let prior = Node::If {
        id: id("branch"),
        condition: true,
        then_body: vec![
            node("then_n", set(Input::Integer(-4), "n")),
            node("then_other", set(Input::Integer(2), "later")),
        ],
        else_body: vec![node("else_n", set(Input::Integer(-5), "n"))],
    };
    let mut draft = flow(vec![prior]).unwrap();
    let slot_after_branch = slot(&draft, Some("branch"), None);
    let left = canonical_field("number.add", "left");
    let select = |field: &lensweft_catalog::Field, target: Option<&Id>| {
        draft.editor().prior_produced_fixed_scalar_sources(
            PriorTextTarget::Insert(&slot_after_branch),
            "number.add",
            1,
            field,
            target,
        )
    };
    assert_eq!(select(left, Some(&id("sum"))).unwrap(), vec![&id("n")]);
    assert!(select(left, Some(&id("n"))).unwrap().is_empty());
    // Output not chosen yet is a local draft state, not permission to commit.
    assert_eq!(select(left, None).unwrap(), vec![&id("n")]);
    assert!(select(left, Some(&id("truth"))).is_err());
    assert!(select(left, Some(&id("missing"))).is_err());
    assert!(select(canonical_field("boolean.not", "value"), None).is_err());
    assert!(select(canonical_field("number.add", "result"), None).is_err());
    assert!(select(
        &lensweft_catalog::Field {
            key: left.key,
            role: lensweft_catalog::Role::Input,
            ty: lensweft_catalog::FieldType::Integer,
            required: left.required,
            choices: lensweft_catalog::Choices::Unspecified
        },
        None
    )
    .is_err());
    insert(
        &mut draft,
        "add",
        Some("branch"),
        action(
            "number.add",
            1,
            &[("left", reference("n")), ("right", Input::Integer(2))],
            "result",
            "sum",
        ),
    );
    insert(
        &mut draft,
        "compare",
        Some("add"),
        compare(reference("sum")),
    );
    let doc = draft.editor().document();
    let source = canonical_field("number.compare", "left");
    let compare_node = id("compare");
    let at_compare = PriorTextTarget::Saved {
        workflow: doc.id(),
        revision: doc.revision(),
        node: &compare_node,
    };
    assert_eq!(
        draft
            .editor()
            .prior_produced_fixed_scalar_sources(
                at_compare,
                "number.compare",
                1,
                source,
                Some(&id("truth"))
            )
            .unwrap(),
        vec![&id("n"), &id("sum")]
    );
    assert!(draft
        .editor()
        .prior_produced_fixed_scalar_sources(at_compare, "number.add", 1, left, Some(&id("sum")))
        .is_err());
    assert!(draft
        .editor()
        .prior_produced_fixed_scalar_sources(
            at_compare,
            "number.compare",
            1,
            canonical_field("number.compare", "operator"),
            None
        )
        .is_err());
    let after_compare = slot(&draft, Some("compare"), None);
    let not = canonical_field("boolean.not", "value");
    assert_eq!(
        draft
            .editor()
            .prior_produced_fixed_scalar_sources(
                PriorTextTarget::Insert(&after_compare),
                "boolean.not",
                1,
                not,
                Some(&id("final"))
            )
            .unwrap(),
        vec![&id("truth")]
    );
    assert!(
        draft
            .editor()
            .prior_produced_fixed_scalar_sources(
                PriorTextTarget::Insert(&slot_after_branch),
                "number.add",
                1,
                left,
                None
            )
            .is_err(),
        "stale revision"
    );
    assert!(
        draft
            .editor()
            .prior_produced_fixed_scalar_sources(
                PriorTextTarget::Insert(&after_compare),
                "boolean.not",
                2,
                not,
                Some(&id("final"))
            )
            .is_err(),
        "unapproved version"
    );
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let _ = draft
        .editor()
        .prior_produced_fixed_scalar_sources(
            PriorTextTarget::Insert(&after_compare),
            "boolean.not",
            1,
            not,
            Some(&id("truth")),
        )
        .unwrap();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
}
