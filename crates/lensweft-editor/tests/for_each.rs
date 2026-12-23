use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Branch, BranchStep, Command, EditError, EditorSession, Id, IfV2Condition,
    Input, InsertionSlot, Node, Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn var(name: &str, ty: Scalar) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope: Scope::Local,
    }
}

fn split() -> Node {
    Node::Action {
        id: id("split"),
        action: Action::catalog(
            "text.split",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Text("a,b".into())),
                    ("delimiter".into(), Input::Text(",".into())),
                ]
                .into(),
                outputs: [("parts".into(), id("parts"))].into(),
            },
        )
        .unwrap(),
    }
}

fn trim(source: &str, dest: &str) -> Action {
    Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), Input::Variable(id(source)))].into(),
            outputs: [("text".into(), id(dest))].into(),
        },
    )
    .unwrap()
}

fn draft() -> WorkflowDraft {
    let doc = WorkflowDocument::with_variables(
        id("flow"),
        0,
        vec![split()],
        vec![
            var("parts", Scalar::List),
            var("other", Scalar::List),
            var("result", Scalar::Text),
            var("later", Scalar::Text),
        ],
    )
    .unwrap();
    WorkflowDraft::new("Loop", EditorSession::new(doc))
}

fn slot(d: &WorkflowDraft, path: &[(&str, Branch)], left: Option<&str>) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: path
            .iter()
            .map(|(p, b)| BranchStep {
                parent: id(p),
                branch: *b,
            })
            .collect(),
        left: left.map(id),
        right: None,
    }
}

fn insert(slot: InsertionSlot, source: &str, item: Variable) -> Command {
    Command::InsertForEach {
        slot,
        node_id: id("each"),
        items: id(source),
        item,
    }
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(d) = decode(bytes).unwrap() else {
        panic!("expected editable loop")
    };
    assert_eq!(d.to_bytes().unwrap(), bytes);
    d
}

#[test]
fn pinned_insert_if_body_roundtrip_and_undo_preserve_prior_wire() {
    let mut d = draft();
    let old = d.to_bytes().unwrap();
    let gap = slot(&d, &[], Some("split"));
    assert_eq!(d.editor().for_each_sources(&gap).unwrap(), [&id("parts")]);
    let cmd = insert(gap, "parts", var("word", Scalar::Text));
    d.dispatch(cmd.clone()).unwrap();
    assert!(matches!(
        d.dispatch(cmd),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(d.editor().undo_depth(), 1);
    let body = [("each", Branch::Body)];
    d.dispatch(Command::InsertIfV2 {
        slot: slot(&d, &body, None),
        node_id: id("check"),
        condition: IfV2Condition::Literal(true),
    })
    .unwrap();
    d.dispatch(Command::InsertAction {
        slot: slot(&d, &[body[0], ("check", Branch::Then)], None),
        node_id: id("clean"),
        action: trim("word", "result"),
    })
    .unwrap();
    let bytes = d.to_bytes().unwrap();
    let reopened = reopen(&bytes);
    assert_eq!(reopened.editor().document(), d.editor().document());
    let wire: Value = serde_json::from_slice(&bytes).unwrap();
    let node = &wire["body"][1];
    assert_eq!(node["kind"], "for_each");
    assert_eq!(node["body"][0]["version"], 2);
    assert_eq!(node["body"][0]["then"][0]["inputs"]["text"]["id"], "word");
    for _ in 0..3 {
        d.dispatch(Command::Undo).unwrap();
    }
    let expected = String::from_utf8(old)
        .unwrap()
        .replace("\"revision\": 0", "\"revision\": 6");
    assert_eq!(d.to_bytes().unwrap(), expected.as_bytes());
}

#[test]
fn requires_prior_text_list_and_exclusive_item_and_revalidates_edits() {
    let mut d = draft();
    let before = d.to_bytes().unwrap();
    for (source, item) in [
        ("other", var("word", Scalar::Text)),
        ("parts", var("word", Scalar::Boolean)),
        ("parts", var("each", Scalar::Text)),
        ("parts", var("result", Scalar::Text)),
    ] {
        assert!(d
            .dispatch(insert(slot(&d, &[], Some("split")), source, item))
            .is_err());
        assert_eq!(d.to_bytes().unwrap(), before);
    }
    d.dispatch(insert(
        slot(&d, &[], Some("split")),
        "parts",
        var("word", Scalar::Text),
    ))
    .unwrap();
    d.dispatch(Command::InsertAction {
        slot: slot(&d, &[("each", Branch::Body)], None),
        node_id: id("clean"),
        action: trim("word", "result"),
    })
    .unwrap();
    let pinned = d.to_bytes().unwrap();
    assert_eq!(
        d.dispatch(Command::InsertAction {
            slot: slot(&d, &[("each", Branch::Body)], Some("clean")),
            node_id: id("overwrite_item"),
            action: trim("result", "word")
        }),
        Err(EditError::InvalidScope)
    );
    for action in [
        trim("word", "later"),
        trim("result", "later"),
        trim("later", "word"),
    ] {
        assert!(d
            .dispatch(Command::InsertAction {
                slot: slot(&d, &[], Some("each")),
                node_id: id("invalid"),
                action
            })
            .is_err());
    }
    assert!(d
        .dispatch(Command::DeleteAction {
            workflow: id("flow"),
            revision: 2,
            scope: vec![],
            node_id: id("split")
        })
        .is_err());
    assert_eq!(d.to_bytes().unwrap(), pinned);
    assert_eq!(d.editor().undo_depth(), 2);
    let original: Value = serde_json::from_slice(&pinned).unwrap();
    for (path, value) in [
        ("/body/1/kind", json!("future_loop")),
        ("/body/1/items", json!("other")),
        ("/variables/4/scope", json!("output")),
        ("/body/1/item", json!("result")),
    ] {
        let mut wire = original.clone();
        *wire.pointer_mut(path).unwrap() = value;
        let bytes = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::ReadOnly(kept) = decode(&bytes).unwrap() else {
            panic!("accepted {path}")
        };
        assert_eq!(kept.original_bytes(), bytes);
    }
}

#[test]
fn deleting_enclosing_if_retires_loop_local_and_undo_restores_it() {
    let mut d = draft();
    d.dispatch(Command::InsertIfV2 {
        slot: slot(&d, &[], Some("split")),
        node_id: id("condition"),
        condition: IfV2Condition::Literal(false),
    })
    .unwrap();
    d.dispatch(insert(
        slot(&d, &[("condition", Branch::Else)], None),
        "parts",
        var("word", Scalar::Text),
    ))
    .unwrap();
    let original = d.editor().document().clone();
    d.dispatch(Command::DeleteIfV2 {
        workflow: id("flow"),
        revision: 2,
        node_id: id("condition"),
        scope: vec![],
    })
    .unwrap();
    assert_eq!(d.editor().document().variables().len(), 4);
    d.dispatch(Command::Undo).unwrap();
    let restored = reopen(&d.to_bytes().unwrap());
    assert_eq!(
        restored.editor().document().variables(),
        original.variables()
    );
    assert_eq!(restored.editor().document().body(), original.body());
}

#[test]
fn boolean_written_in_body_is_available_to_if_only_inside_loop() {
    let mut d = draft();
    d.dispatch(insert(
        slot(&d, &[], Some("split")),
        "parts",
        var("word", Scalar::Text),
    ))
    .unwrap();
    let scope = [("each", Branch::Body)];
    let compare = Action::catalog(
        lensweft_catalog::TEXT_COMPARE_ID,
        1,
        Bindings {
            inputs: [
                ("left".into(), Input::Variable(id("word"))),
                ("right".into(), Input::Text("a".into())),
                ("operator".into(), Input::Text("eq".into())),
            ]
            .into(),
            outputs: [("result".into(), id("flag"))].into(),
        },
    )
    .unwrap();
    // Text Compare requires an existing destination, even inside a loop.
    assert_eq!(
        d.dispatch(Command::InsertActionWithLocal {
            slot: slot(&d, &scope, None),
            node_id: id("compare"),
            action: compare.clone(),
            variable: var("flag", Scalar::Boolean),
        }),
        Err(EditError::InvalidScope)
    );
    d.dispatch(Command::AddVariable {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        variable: var("flag", Scalar::Boolean),
    })
    .unwrap();
    d.dispatch(Command::InsertAction {
        slot: slot(&d, &scope, None),
        node_id: id("compare"),
        action: compare,
    })
    .unwrap();
    let inside = slot(&d, &scope, Some("compare"));
    assert_eq!(
        d.editor()
            .if_v2_sources(lensweft_editor::IfV2Target::Insert(&inside))
            .unwrap(),
        [&id("flag")]
    );
    let condition = |slot, node| Command::InsertIfV2 {
        slot,
        node_id: id(node),
        condition: IfV2Condition::Variable(id("flag")),
    };
    d.dispatch(condition(inside, "inside")).unwrap();
    assert_eq!(
        d.dispatch(condition(slot(&d, &[], Some("each")), "after")),
        Err(EditError::InvalidScope)
    );
    reopen(&d.to_bytes().unwrap());
}

#[test]
fn nested_binders_are_distinct_and_depth_is_bounded_before_execution() {
    let mut vars = vec![var("parts", Scalar::List)];
    let mut body = Vec::new();
    for level in 0..=lensweft_editor::MAX_CONTROL_DEPTH {
        let item = var(&format!("word{level}"), Scalar::Text);
        body = vec![Node::ForEach {
            id: id(&format!("each{level}")),
            items: id("parts"),
            item: item.id.clone(),
            body,
        }];
        vars.push(item);
        let doc = WorkflowDocument::with_variables(
            id("flow"),
            0,
            vec![split(), body[0].clone()],
            vars.clone(),
        );
        if level == lensweft_editor::MAX_CONTROL_DEPTH {
            assert_eq!(doc, Err(EditError::InvalidScope));
        } else {
            doc.unwrap();
        }
    }
}
