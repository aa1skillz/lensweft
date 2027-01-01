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
    // Inside a loop too, a step makes its own value.
    d.dispatch(Command::InsertActionWithLocals {
        slot: slot(&d, &scope, None),
        node_id: id("compare"),
        action: compare,
        variables: vec![var("flag", Scalar::Boolean)],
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
            cells: vec![],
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

fn looped() -> WorkflowDraft {
    let mut d = draft();
    d.dispatch(insert(
        slot(&d, &[], Some("split")),
        "parts",
        var("word", Scalar::Text),
    ))
    .unwrap();
    d.dispatch(Command::InsertForEach {
        slot: slot(&d, &[("each", Branch::Body)], None),
        node_id: id("inner"),
        items: id("parts"),
        item: var("letter", Scalar::Text),
    })
    .unwrap();
    d.dispatch(Command::InsertAction {
        slot: slot(&d, &[("each", Branch::Body), ("inner", Branch::Body)], None),
        node_id: id("clean"),
        action: trim("word", "result"),
    })
    .unwrap();
    d
}

/// Everything saved except the revision, which advances on Undo too.
fn content(d: &WorkflowDraft) -> Value {
    let mut wire: Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
    wire["revision"] = Value::Null;
    wire
}

fn one_undo(d: &mut WorkflowDraft, command: Command) {
    let (before, depth) = (content(d), d.editor().undo_depth());
    d.dispatch(command).unwrap();
    let after = content(d);
    assert_ne!(after, before);
    assert_eq!(d.editor().undo_depth(), depth + 1);
    reopen(&d.to_bytes().unwrap());
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(content(d), before);
}

/// Before the loop, another step gives a list of its own.
fn looped_with_two_lists() -> WorkflowDraft {
    let mut d = looped();
    let mut second = split();
    let Node::Action { id: node, action } = &mut second else {
        unreachable!()
    };
    *node = id("split_two");
    let Action::Catalog(split_two) = &*action else {
        unreachable!()
    };
    let mut bindings = split_two.bindings().clone();
    bindings.outputs.insert("parts".into(), id("other"));
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            right: Some(id("each")),
            ..slot(&d, &[], Some("split"))
        },
        node_id: id("split_two"),
        action: Action::catalog("text.split", 1, bindings).unwrap(),
    })
    .unwrap();
    d
}

#[test]
fn saved_loop_changes_list_and_renames_item_with_one_undo_each() {
    let mut d = looped_with_two_lists();
    let revision = d.editor().document().revision();
    assert_eq!(
        d.editor()
            .saved_for_each_sources(&id("flow"), revision, &id("each"))
            .unwrap(),
        [&id("parts"), &id("other")]
    );
    assert!(d
        .editor()
        .saved_for_each_sources(&id("flow"), revision, &id("split"))
        .is_err());
    one_undo(
        &mut d,
        Command::SetForEachItems {
            workflow: id("flow"),
            revision,
            node_id: id("each"),
            items: id("other"),
        },
    );
    let revision = d.editor().document().revision();
    one_undo(
        &mut d,
        Command::RenameForEachItem {
            workflow: id("flow"),
            revision,
            node_id: id("each"),
            name: "Tên khách".into(),
        },
    );
    let revision = d.editor().document().revision();
    let depth = d.editor().undo_depth();
    let pinned = d.to_bytes().unwrap();
    // Text, unknown and unassigned sources, and unusable names, change nothing.
    for items in ["result", "missing", "word"] {
        assert!(d
            .dispatch(Command::SetForEachItems {
                workflow: id("flow"),
                revision,
                node_id: id("each"),
                items: id(items),
            })
            .is_err());
    }
    for name in ["", " padded", "RESULT", "letter"] {
        assert_eq!(
            d.dispatch(Command::RenameForEachItem {
                workflow: id("flow"),
                revision,
                node_id: id("each"),
                name: name.into(),
            }),
            Err(EditError::InvalidVariableName)
        );
    }
    // The current values are not an edit.
    d.dispatch(Command::SetForEachItems {
        workflow: id("flow"),
        revision,
        node_id: id("each"),
        items: id("parts"),
    })
    .unwrap();
    d.dispatch(Command::RenameForEachItem {
        workflow: id("flow"),
        revision,
        node_id: id("each"),
        name: "word".into(),
    })
    .unwrap();
    assert_eq!(d.to_bytes().unwrap(), pinned);
    assert_eq!(d.editor().undo_depth(), depth);
}

#[test]
fn a_loop_takes_another_list_and_another_name_as_one_edit_or_not_at_all() {
    let mut d = looped_with_two_lists();
    let change = |d: &WorkflowDraft, items: &str, name: &str| Command::ChangeForEach {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id("each"),
        items: id(items),
        name: name.into(),
    };
    let depth = d.editor().undo_depth();
    let before = d.to_bytes().unwrap();
    // The one that cannot be takes the other with it.
    for (items, name) in [
        ("missing", "Tên khách"),
        ("word", "Tên khách"),
        ("other", ""),
        ("other", "RESULT"),
    ] {
        let refused = change(&d, items, name);
        assert!(d.dispatch(refused).is_err(), "{items} {name:?}");
        assert_eq!(d.to_bytes().unwrap(), before, "{items} {name:?}");
        assert_eq!(d.editor().undo_depth(), depth);
    }
    let same = change(&d, "parts", "word");
    d.dispatch(same).unwrap();
    assert_eq!(d.to_bytes().unwrap(), before);
    for (items, name) in [("other", "Tên khách"), ("parts", "x"), ("other", "word")] {
        let both = change(&d, items, name);
        one_undo(&mut d, both);
    }
    let mut late = change(&d, "other", "late");
    if let Command::ChangeForEach { revision, .. } = &mut late {
        *revision += 1;
    }
    assert!(d.dispatch(late).is_err());
}

#[test]
fn whole_loop_deletes_and_moves_within_its_sequence_with_one_undo() {
    let mut d = looped();
    let revision = d.editor().document().revision();
    one_undo(
        &mut d,
        Command::DeleteForEach {
            workflow: id("flow"),
            revision,
            scope: vec![],
            node_id: id("each"),
        },
    );
    let log = |d: &WorkflowDraft| Command::InsertAction {
        slot: slot(d, &[], Some("each")),
        node_id: id("note"),
        action: Action::Log {
            message: "done".into(),
        },
    };
    d.dispatch(log(&d)).unwrap();
    let end = slot(&d, &[], Some("note"));
    one_undo(
        &mut d,
        Command::MoveForEach {
            slot: end,
            node_id: id("each"),
        },
    );
    // Its list must still be assigned before it.
    let pinned = d.to_bytes().unwrap();
    let first = InsertionSlot {
        right: Some(id("split")),
        ..slot(&d, &[], None)
    };
    assert_eq!(
        d.dispatch(Command::MoveForEach {
            slot: first,
            node_id: id("each"),
        }),
        Err(EditError::InvalidScope)
    );
    assert_eq!(d.to_bytes().unwrap(), pinned);
    // Deleting the loop for real retires both item declarations.
    d.dispatch(Command::DeleteForEach {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: vec![],
        node_id: id("each"),
    })
    .unwrap();
    assert_eq!(d.editor().document().variables().len(), 4);
}

#[test]
fn copied_loop_reads_its_own_items_and_is_one_undo() {
    let mut d = looped();
    let gap = slot(&d, &[], Some("each"));
    let nodes = vec![
        (id("each"), id("each_2")),
        (id("inner"), id("inner_2")),
        (id("clean"), id("clean_2")),
    ];
    let items = vec![
        (id("word"), var("word_2", Scalar::Text)),
        (id("letter"), var("letter_2", Scalar::Text)),
    ];
    let copy = |nodes, items| Command::DuplicateForEach {
        slot: gap.clone(),
        node_id: id("each"),
        nodes,
        items,
    };
    let pinned = d.to_bytes().unwrap();
    let mut colliding = nodes.clone();
    colliding[2].1 = id("split");
    let mut taken = items.clone();
    taken[1].1 = var("result", Scalar::Text);
    for refused in [
        copy(nodes[..2].to_vec(), items.clone()),
        copy(nodes.clone(), items[..1].to_vec()),
        copy(colliding, items.clone()),
        copy(nodes.clone(), taken),
    ] {
        assert!(d.dispatch(refused).is_err());
        assert_eq!(d.to_bytes().unwrap(), pinned);
    }
    one_undo(&mut d, copy(nodes.clone(), items.clone()));
    let revision = d.editor().document().revision();
    d.dispatch(Command::DuplicateForEach {
        slot: InsertionSlot { revision, ..gap },
        node_id: id("each"),
        nodes,
        items,
    })
    .unwrap();
    let wire = content(&d);
    let copy = &wire["body"][2];
    assert_eq!(copy["items"], "parts");
    assert_eq!(copy["item"], "word_2");
    let clean = &copy["body"][0]["body"][0];
    assert_eq!(clean["inputs"]["text"]["id"], "word_2");
    assert_eq!(clean["outputs"]["text"], "result");
    assert_eq!(
        wire["body"][1]["body"][0]["body"][0]["inputs"]["text"]["id"],
        "word"
    );
}
