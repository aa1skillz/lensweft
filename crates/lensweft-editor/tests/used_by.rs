use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, CatalogAction, Command, EditError, Id, Input, MessagePart, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use serde_json::json;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn log(step: &str, input: &str) -> Node {
    let part = MessagePart::Text(id(input));
    Node::Action {
        id: id(step),
        action: Action::Catalog(
            CatalogAction::log_parts(vec![part.clone(), MessagePart::Literal("x".into()), part])
                .unwrap(),
        ),
    }
}

#[test]
fn reads_by_id_once_per_step_in_document_order_without_mutation() {
    let input = |key| Variable {
        id: id(key),
        name: "Same".into(),
        ty: Scalar::Text,
        scope: Scope::Input,
    };
    let document = WorkflowDocument::with_variables(
        id("flow"),
        7,
        vec![
            log("z", "x"),
            Node::If {
                id: id("branch"),
                condition: true,
                then_body: vec![log("b", "y"), log("c", "x")],
                else_body: vec![log("a", "x")],
            },
            log("last", "x"),
        ],
        vec![input("x"), input("y"), input("unused")],
    )
    .unwrap();
    let before = document.clone();
    let steps = document.input_used_by(&id("x")).unwrap();
    assert_eq!(steps, [&id("z"), &id("c"), &id("a"), &id("last")]);
    assert_eq!(document.input_used_by(&id("y")).unwrap(), [&id("b")]);
    assert_eq!(document.input_used_by(&id("unused")), Some(vec![]));
    assert_eq!(document.input_used_by(&id("missing")), None);
    assert_eq!(document, before);
}

fn call_draft() -> WorkflowDraft {
    let flow = json!({
        "schema_version": 1, "workflow_id": "flow", "name": "Flow", "revision": 1,
        "layout": {"positions": {}}, "resources": [],
        "variables": [
            {"id":"source","name":"Source","type":"Text","scope":"input"},
            {"id":"unused","name":"Unused","type":"Integer","scope":"input",
             "default":{"type":"Integer","value":42}},
            {"id":"dest","name":"Result","type":"Text","scope":"local"}
        ],
        "body": [{"kind":"call","version":1,"id":"call","subflow":"tidy",
            "inputs":{"first":{"kind":"variable","id":"source"},
                      "second":{"kind":"variable","id":"source"}},
            "outputs":{"out":"dest"}}],
        "subflows": [{"id":"tidy","name":"Tidy","layout":{"positions":{}},
            "variables":[
                {"id":"first","name":"First","type":"Text","scope":"input"},
                {"id":"second","name":"Second","type":"Text","scope":"input"},
                {"id":"out","name":"Out","type":"Text","scope":"output"}
            ],
            "body":[{"id":"trim","kind":"action","action":"text.trim","version":1,
                "inputs":{"text":{"kind":"variable","id":"first"}},"outputs":{"text":"out"}}]
        }]
    });
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
    else {
        panic!("editable workflow")
    };
    draft
}

#[test]
fn call_reads_arguments_once_and_keeps_callee_declarations_separate() {
    let draft = call_draft();
    let document = draft.editor().document();
    assert_eq!(
        document.input_used_by(&id("source")).unwrap(),
        [&id("call")]
    );
    assert_eq!(document.input_used_by(&id("dest")), None);
    assert_eq!(document.input_used_by(&id("first")), None);
    let callee = &document.subflow(&id("tidy")).unwrap().document;
    assert_eq!(callee.input_used_by(&id("first")).unwrap(), [&id("trim")]);
}

fn remove(workflow: &str, revision: u64, variable: &str) -> Command {
    Command::RemoveWorkflowInput {
        workflow: id(workflow),
        revision,
        variable: id(variable),
    }
}

#[test]
fn removing_an_unused_input_round_trips_and_restores_its_position_and_default() {
    let mut draft = call_draft();
    let before = draft.editor().document().clone();
    draft.dispatch(remove("flow", 1, "unused")).unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let after = draft.editor().document();
    assert_eq!(after.revision(), 2);
    assert_eq!(after.saved_value(&id("unused")), None);
    assert_eq!(after.input_used_by(&id("unused")), None);
    assert_eq!(after.input_used_by(&id("dest")), None);
    let mut remaining = before.variables().to_vec();
    remaining.remove(1);
    assert_eq!(after.variables(), remaining);
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(back) = decode(&bytes).unwrap() else {
        panic!("editable workflow")
    };
    assert_eq!(back.editor().document(), after);

    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().undo_depth(), 0);
    let restored = draft.editor().document();
    assert_eq!(restored.variables(), before.variables());
    assert_eq!(restored.input_used_by(&id("unused")), Some(vec![]));
    let key = id("unused");
    assert!(before.saved_value(&key).is_some());
    assert_eq!(restored.saved_value(&key), before.saved_value(&key));
    draft.redo().unwrap();
    assert!(!draft.can_redo());
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_eq!(draft.editor().document().variables(), remaining);
    assert_eq!(draft.editor().document().saved_value(&key), None);
}

#[test]
fn refused_input_removals_preserve_bytes_and_redo() {
    let mut draft = call_draft();
    draft.dispatch(remove("flow", 1, "unused")).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    let before = draft.to_bytes().unwrap();
    let revision = draft.editor().document().revision();
    for (command, error) in [
        (
            remove("other", revision, "unused"),
            EditError::WrongWorkflow,
        ),
        (
            remove("flow", 1, "unused"),
            EditError::StaleRevision {
                expected: 1,
                actual: revision,
            },
        ),
        (
            remove("flow", revision, "source"),
            EditError::InvalidBinding,
        ),
        (remove("flow", revision, "dest"), EditError::InvalidScope),
        (remove("flow", revision, "missing"), EditError::InvalidScope),
    ] {
        assert_eq!(draft.dispatch(command), Err(error));
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.can_redo());
    }
    draft.redo().unwrap();
}

fn remove_output(workflow: &str, revision: u64, variable: &str) -> Command {
    Command::RemoveWorkflowOutput {
        workflow: id(workflow),
        revision,
        variable: id(variable),
    }
}

fn content(draft: &WorkflowDraft) -> serde_json::Value {
    let mut saved: serde_json::Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    saved.as_object_mut().unwrap().remove("revision");
    saved
}

#[test]
fn withdrawing_outputs_preserves_call_and_reader_and_removes_only_unused_declarations() {
    let mut flow = content(&call_draft());
    flow["revision"] = json!(1);
    flow["variables"][2]["scope"] = json!("output");
    flow["variables"].as_array_mut().unwrap().insert(
        1,
        json!({"id":"empty","name":"Empty","type":"Integer","scope":"output"}),
    );
    flow["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"next","name":"Next","type":"Text","scope":"local"}));
    flow["body"].as_array_mut().unwrap().push(json!({
        "id":"read","kind":"action","action":"text.trim","version":1,
        "inputs":{"text":{"kind":"variable","id":"dest"}},"outputs":{"text":"next"}
    }));
    for key in ["dest", "empty"] {
        let OpenedWorkflow::Editable(mut draft) =
            decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
        else {
            panic!("editable workflow")
        };
        let before = content(&draft);
        let mut after = before.clone();
        if key == "dest" {
            after["variables"][3]["scope"] = json!("local");
        } else {
            after["variables"].as_array_mut().unwrap().remove(1);
        }
        draft.dispatch(remove_output("flow", 1, key)).unwrap();
        assert_eq!(draft.editor().document().revision(), 2);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(content(&draft), after);
        let OpenedWorkflow::Editable(back) = decode(&draft.to_bytes().unwrap()).unwrap() else {
            panic!("editable workflow")
        };
        assert_eq!(back.editor().document(), draft.editor().document());
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(content(&draft), before);
        draft.redo().unwrap();
        assert!(!draft.can_redo());
        assert_eq!(content(&draft), after);
    }
}

#[test]
fn output_removal_checks_document_revision_and_scope_without_consuming_redo() {
    let mut draft = call_draft().open_subflow(&id("tidy")).unwrap();
    let old = draft.editor().document().revision();
    draft.dispatch(remove_output("tidy", old, "out")).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    let before = draft.to_bytes().unwrap();
    let actual = draft.editor().document().revision();
    for (command, error) in [
        (
            remove_output("flow", actual, "out"),
            EditError::WrongWorkflow,
        ),
        (
            remove_output("tidy", old, "out"),
            EditError::StaleRevision {
                expected: old,
                actual,
            },
        ),
        (
            remove_output("tidy", actual, "first"),
            EditError::InvalidScope,
        ),
        (
            remove_output("tidy", actual, "absent"),
            EditError::InvalidScope,
        ),
    ] {
        assert_eq!(draft.dispatch(command), Err(error));
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.can_redo());
    }
    draft.redo().unwrap();
    let revision = draft.editor().document().revision();
    assert_eq!(
        draft.dispatch(remove_output("tidy", revision, "out")),
        Err(EditError::InvalidScope)
    );
}

#[test]
fn a_same_named_replacement_output_does_not_inherit_a_call_mapping() {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    let revision = child.editor().document().revision();
    child
        .dispatch(remove_output("tidy", revision, "out"))
        .unwrap();
    child
        .dispatch(Command::RenameVariable {
            workflow: id("tidy"),
            revision: child.editor().document().revision(),
            variable: id("out"),
            name: "Internal".into(),
        })
        .unwrap();
    child
        .dispatch(Command::DeclareWorkflowOutput {
            workflow: id("tidy"),
            revision: child.editor().document().revision(),
            variable: Variable {
                id: id("replacement"),
                name: "Out".into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            },
        })
        .unwrap();
    let before = content(&parent);
    let result = parent.dispatch(Command::SetSubflows {
        workflow: id("flow"),
        revision: 1,
        subflows: vec![child.as_subflow()],
    });
    assert_eq!(result, Err(EditError::InvalidBinding));
    assert_eq!(content(&parent), before);
}

#[test]
fn a_replacement_input_cannot_inherit_a_call_binding_by_reusing_a_removed_id() {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    let revision = child.editor().document().revision();
    child.dispatch(remove("tidy", revision, "second")).unwrap();
    let replacement = Command::DeclareWorkflowInput {
        workflow: id("tidy"),
        revision: child.editor().document().revision(),
        variable: Variable {
            id: id("second"),
            name: "Replacement".into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        },
    };
    let replacement_result = child.dispatch(replacement);
    let before = content(&parent);
    let result = parent.dispatch(Command::SetSubflows {
        workflow: id("flow"),
        revision: 1,
        subflows: vec![child.as_subflow()],
    });
    assert_eq!(result, Err(EditError::InvalidBinding));
    assert_eq!(content(&parent), before);
    assert_eq!(replacement_result, Err(EditError::InvalidId));
}

#[test]
fn an_unmapped_removed_port_is_allowed() {
    let mut parent = call_draft();
    parent
        .dispatch(Command::SetCall {
            workflow: id("flow"),
            revision: 1,
            node_id: id("call"),
            inputs: [(id("first"), Input::Variable(id("source")))].into(),
            outputs: [(id("out"), id("dest"))].into(),
        })
        .unwrap();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child
        .dispatch(remove(
            "tidy",
            child.editor().document().revision(),
            "second",
        ))
        .unwrap();
    parent
        .dispatch(Command::SetSubflows {
            workflow: id("flow"),
            revision: parent.editor().document().revision(),
            subflows: vec![child.as_subflow()],
        })
        .unwrap();
    let saved = content(&parent);
    assert_eq!(
        saved["body"][0]["inputs"],
        json!({
            "first": {"kind": "variable", "id": "source"}
        })
    );
}

#[test]
fn a_literal_mapping_to_a_removed_port_is_rejected() {
    let mut parent = call_draft();
    parent
        .dispatch(Command::SetCall {
            workflow: id("flow"),
            revision: 1,
            node_id: id("call"),
            inputs: [
                (id("first"), Input::Text("literal".into())),
                (id("second"), Input::Text("still mapped".into())),
            ]
            .into(),
            outputs: [(id("out"), id("dest"))].into(),
        })
        .unwrap();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child
        .dispatch(remove(
            "tidy",
            child.editor().document().revision(),
            "second",
        ))
        .unwrap();
    let before = content(&parent);
    assert_eq!(
        parent.dispatch(Command::SetSubflows {
            workflow: id("flow"),
            revision: parent.editor().document().revision(),
            subflows: vec![child.as_subflow()],
        }),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(content(&parent), before);
}

#[test]
fn removed_port_ids_stay_reserved_across_redo_and_allow_fresh_declarations() {
    for scope in [Scope::Input, Scope::Output] {
        let mut draft = call_draft();
        let declare = |key: &str, revision| {
            let workflow = id("flow");
            let variable = Variable {
                id: id(key),
                name: "Extra".into(),
                ty: Scalar::Text,
                scope,
            };
            if scope == Scope::Input {
                Command::DeclareWorkflowInput {
                    workflow,
                    revision,
                    variable,
                }
            } else {
                Command::DeclareWorkflowOutput {
                    workflow,
                    revision,
                    variable,
                }
            }
        };
        draft.dispatch(declare("extra", 1)).unwrap();
        let removal = if scope == Scope::Input {
            remove("flow", 2, "extra")
        } else {
            remove_output("flow", 2, "extra")
        };
        draft.dispatch(removal).unwrap();
        draft.dispatch(Command::Undo).unwrap();
        draft.dispatch(Command::Undo).unwrap();
        draft.redo().unwrap();
        draft.redo().unwrap();
        let before = draft.to_bytes().unwrap();
        let revision = draft.editor().document().revision();
        assert!(!draft.editor().can_allocate_declaration_id(&id("extra")));
        assert!(draft.would_take(declare("extra", revision)).is_err());
        assert_eq!(
            draft.dispatch(declare("extra", revision)),
            Err(EditError::InvalidId)
        );
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 2);
        assert!(draft.editor().can_allocate_declaration_id(&id("fresh")));
        draft.dispatch(declare("fresh", revision)).unwrap();
    }
}

#[test]
fn copied_call_cannot_bind_a_replacement_input_after_reopening_the_subflow() {
    let mut parent = call_draft();
    let steps = parent.copy_steps(&[], &[id("call")]).unwrap();
    let apply = |parent: &mut WorkflowDraft, child: &WorkflowDraft| {
        parent
            .dispatch(Command::SetSubflows {
                workflow: id("flow"),
                revision: parent.editor().document().revision(),
                subflows: vec![child.as_subflow()],
            })
            .unwrap();
    };
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child
        .dispatch(remove(
            "tidy",
            child.editor().document().revision(),
            "second",
        ))
        .unwrap();
    assert_eq!(
        parent.dispatch(Command::SetSubflows {
            workflow: id("flow"),
            revision: parent.editor().document().revision(),
            subflows: vec![child.as_subflow()],
        }),
        Err(EditError::InvalidBinding)
    );
    parent
        .dispatch(Command::SetCall {
            workflow: id("flow"),
            revision: parent.editor().document().revision(),
            node_id: id("call"),
            inputs: [(id("first"), Input::Variable(id("source")))].into(),
            outputs: [(id("out"), id("dest"))].into(),
        })
        .unwrap();
    apply(&mut parent, &child);

    // A separate draft still has the withdrawn port. Neither preview nor
    // Apply may reintroduce it, even at the current parent revision.
    let external = call_draft().open_subflow(&id("tidy")).unwrap();
    let restore = Command::SetSubflows {
        workflow: id("flow"),
        revision: parent.editor().document().revision(),
        subflows: vec![external.as_subflow()],
    };
    assert!(parent.would_take(restore.clone()).is_err());
    assert_eq!(parent.dispatch(restore), Err(EditError::InvalidId));

    let mut reopened = parent.open_subflow(&id("tidy")).unwrap();
    let replacement = reopened.dispatch(Command::DeclareWorkflowInput {
        workflow: id("tidy"),
        revision: reopened.editor().document().revision(),
        variable: Variable {
            id: id("second"),
            name: "Replacement".into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        },
    });
    assert_eq!(replacement, Err(EditError::InvalidId));
    parent.dispatch(Command::Undo).unwrap();
    parent.redo().unwrap();
    assert!(!parent
        .open_subflow(&id("tidy"))
        .unwrap()
        .editor()
        .can_allocate_declaration_id(&id("second")));

    // Undo restores the original identity. Renaming it keeps the copy valid.
    parent.dispatch(Command::Undo).unwrap();
    let mut restored = parent.open_subflow(&id("tidy")).unwrap();
    restored
        .dispatch(Command::RenameVariable {
            workflow: id("tidy"),
            revision: restored.editor().document().revision(),
            variable: id("second"),
            name: "Renamed".into(),
        })
        .unwrap();
    apply(&mut parent, &restored);
    parent
        .dispatch(Command::InsertSteps {
            slot: lensweft_editor::InsertionSlot {
                workflow: id("flow"),
                revision: parent.editor().document().revision(),
                scope: vec![],
                left: Some(id("call")),
                right: None,
            },
            steps: Box::new(steps),
            nodes: vec![(id("call"), id("copy"))],
            locals: vec![(
                id("dest"),
                Variable {
                    id: id("copy_dest"),
                    name: "Copy result".into(),
                    ty: Scalar::Text,
                    scope: Scope::Local,
                },
            )],
        })
        .unwrap();
    assert_eq!(
        content(&parent)["body"][1]["inputs"]["second"],
        json!({"kind":"variable","id":"source"})
    );
}

fn copied_call_with_new_port() -> (WorkflowDraft, WorkflowDraft, lensweft_editor::CopiedSteps) {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child
        .dispatch(Command::DeclareWorkflowInput {
            workflow: id("tidy"),
            revision: child.editor().document().revision(),
            variable: Variable {
                id: id("x"),
                name: "X".into(),
                ty: Scalar::Text,
                scope: Scope::Input,
            },
        })
        .unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    let steps = map_and_copy_call(&mut parent);
    (parent, child, steps)
}

fn apply_subflow(parent: &mut WorkflowDraft, child: &WorkflowDraft) -> Result<(), EditError> {
    parent.dispatch(Command::SetSubflows {
        workflow: id("flow"),
        revision: parent.editor().document().revision(),
        subflows: vec![child.as_subflow()],
    })
}

fn map_and_copy_call(parent: &mut WorkflowDraft) -> lensweft_editor::CopiedSteps {
    map_call(parent);
    parent.copy_steps(&[], &[id("call")]).unwrap()
}

fn map_call(parent: &mut WorkflowDraft) {
    map_call_with(parent, Input::Variable(id("source")));
}

fn map_call_with(parent: &mut WorkflowDraft, binding: Input) {
    parent
        .dispatch(Command::SetCall {
            workflow: id("flow"),
            revision: parent.editor().document().revision(),
            node_id: id("call"),
            inputs: [
                (id("first"), Input::Variable(id("source"))),
                (id("second"), Input::Variable(id("source"))),
                (id("x"), binding),
            ]
            .into(),
            outputs: [(id("out"), id("dest"))].into(),
        })
        .unwrap();
}

fn paste_call(
    parent: &mut WorkflowDraft,
    steps: lensweft_editor::CopiedSteps,
) -> Result<(), EditError> {
    let locals = steps
        .declares(parent.editor().document())
        .into_iter()
        .map(|old| {
            (
                old.id.clone(),
                Variable {
                    id: id("copy_dest"),
                    name: "Copy result".into(),
                    ..old.clone()
                },
            )
        })
        .collect();
    let command = Command::InsertSteps {
        slot: lensweft_editor::InsertionSlot {
            workflow: id("flow"),
            revision: parent.editor().document().revision(),
            scope: vec![],
            left: parent
                .editor()
                .document()
                .body()
                .last()
                .map(|n| n.id().clone()),
            right: None,
        },
        steps: Box::new(steps),
        nodes: vec![(id("call"), id("copy"))],
        locals,
    };
    let bytes = parent.to_bytes().unwrap();
    let undo_depth = parent.editor().undo_depth();
    let history = parent.editor().history_state();
    let can_redo = parent.can_redo();
    let preview = parent.would_take(command.clone());
    assert_eq!(parent.to_bytes().unwrap(), bytes, "preview changed bytes");
    assert_eq!(
        parent.editor().undo_depth(),
        undo_depth,
        "preview changed Undo"
    );
    assert_eq!(
        parent.editor().history_state(),
        history,
        "preview changed history state"
    );
    assert_eq!(parent.can_redo(), can_redo, "preview changed Redo");

    // These small fixtures are within the file-size limit, which only dispatch checks.
    let applied = parent.dispatch_step_edit(command);
    assert_eq!(
        preview, applied,
        "paste preview disagrees with Studio paste"
    );
    applied.map_err(Into::into)
}

#[test]
fn undoing_subflow_apply_reserves_ports_before_reopening_for_a_paste() {
    let (mut parent, _, steps) = copied_call_with_new_port();
    parent.dispatch(Command::Undo).unwrap();
    parent.dispatch(Command::Undo).unwrap();

    let reopened = parent.open_subflow(&id("tidy")).unwrap();
    assert!(
        !reopened.editor().can_allocate_declaration_id(&id("x")),
        "Undo of Apply must keep the copied call's retired port reserved",
    );
    assert!(reopened.editor().can_allocate_declaration_id(&id("fresh")));
    assert!(paste_call(&mut parent, steps).is_err());
}

#[test]
fn retained_child_cannot_replace_an_undone_port_but_redo_can_restore_it() {
    let (mut parent, mut child, steps) = copied_call_with_new_port();
    let mapped = content(&parent);
    parent.dispatch(Command::Undo).unwrap();
    parent.dispatch(Command::Undo).unwrap();
    child.dispatch(Command::Undo).unwrap();
    child
        .dispatch(Command::DeclareWorkflowInput {
            workflow: id("tidy"),
            revision: child.editor().document().revision(),
            variable: Variable {
                id: id("x"),
                name: "Replacement".into(),
                ty: Scalar::Text,
                scope: Scope::Input,
            },
        })
        .unwrap();

    for round in 0..2 {
        if round > 0 {
            parent.dispatch(Command::Undo).unwrap();
            parent.dispatch(Command::Undo).unwrap();
        }
        let before = parent.to_bytes().unwrap();
        let apply = parent.dispatch(Command::SetSubflows {
            workflow: id("flow"),
            revision: parent.editor().document().revision(),
            subflows: vec![child.as_subflow()],
        });
        let paste = paste_call(&mut parent, steps.clone());
        assert!(paste.is_err(), "copied Call bound to the replacement input");
        assert_eq!(apply, Err(EditError::InvalidId));
        assert_eq!(parent.to_bytes().unwrap(), before);
        parent.redo().unwrap();
        parent.redo().unwrap();
        assert_eq!(content(&parent), mapped);
    }
    paste_call(&mut parent, steps).unwrap();
}

#[test]
fn subflow_local_survives_repeated_parent_undo_and_redo() {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    let apply = |parent: &mut WorkflowDraft, child: &WorkflowDraft| {
        apply_subflow(parent, child).unwrap();
        content(parent)
    };
    let initial = content(&parent);
    child
        .dispatch(Command::AddVariable {
            workflow: id("tidy"),
            revision: child.editor().document().revision(),
            variable: Variable {
                id: id("x"),
                name: "X".into(),
                ty: Scalar::Text,
                scope: Scope::Local,
            },
        })
        .unwrap();
    let added = apply(&mut parent, &child);
    assert_eq!(
        added["subflows"][0]["variables"][3],
        json!({"id":"x","name":"X","type":"Text","scope":"local"})
    );
    child.dispatch(Command::Undo).unwrap();
    assert_eq!(apply(&mut parent, &child), initial);
    child.redo().unwrap();
    assert_eq!(apply(&mut parent, &child), added);

    let assert_bytes = |draft: &WorkflowDraft, expected: &serde_json::Value| {
        let mut expected = expected.clone();
        expected["revision"] = json!(draft.editor().document().revision());
        let mut bytes = serde_json::to_vec_pretty(&expected).unwrap();
        bytes.push(b'\n');
        assert_eq!(draft.to_bytes().unwrap(), bytes);
    };
    for _ in 0..2 {
        for expected in [&initial, &added, &initial] {
            parent.dispatch(Command::Undo).unwrap();
            assert_bytes(&parent, expected);
        }
        for expected in [&added, &initial, &added] {
            parent.redo().unwrap();
            assert_bytes(&parent, expected);
        }
        assert!(!parent.can_redo());
    }
}

struct CopiedCallAfterLocalRemoval {
    parent: WorkflowDraft,
    retained: WorkflowDraft,
    steps: lensweft_editor::CopiedSteps,
    local: serde_json::Value,
    removed: serde_json::Value,
}

fn copied_call_after_local_removal() -> CopiedCallAfterLocalRemoval {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child
        .dispatch(Command::AddVariable {
            workflow: id("tidy"),
            revision: child.editor().document().revision(),
            variable: Variable {
                id: id("x"),
                name: "X".into(),
                ty: Scalar::Text,
                scope: Scope::Local,
            },
        })
        .unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    let local = content(&parent);
    child.dispatch(Command::Undo).unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    let removed = content(&parent);

    let mut retained = parent.open_subflow(&id("tidy")).unwrap();
    retained
        .dispatch(declare_input_x(&retained, "Replacement"))
        .unwrap();
    child.dispatch(declare_input_x(&child, "Original")).unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    let steps = map_and_copy_call(&mut parent);
    CopiedCallAfterLocalRemoval {
        parent,
        retained,
        steps,
        local,
        removed,
    }
}

fn declare_input_x(draft: &WorkflowDraft, name: &str) -> Command {
    Command::DeclareWorkflowInput {
        workflow: id("tidy"),
        revision: draft.editor().document().revision(),
        variable: Variable {
            id: id("x"),
            name: name.into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        },
    }
}

#[test]
fn copied_call_rejects_direct_replacement_of_restored_local() {
    let CopiedCallAfterLocalRemoval {
        mut parent,
        retained,
        steps,
        local,
        ..
    } = copied_call_after_local_removal();
    for _ in 0..3 {
        parent.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(content(&parent), local);
    assert!(parent.can_redo());
    let before = parent.to_bytes().unwrap();
    let history = parent.editor().history_state();

    let apply = apply_subflow(&mut parent, &retained);
    let paste = paste_call(&mut parent, steps);
    assert!(paste.is_err(), "copied Call bound to the replacement input");
    assert_eq!(apply, Err(EditError::InvalidId));
    assert_eq!(parent.to_bytes().unwrap(), before);
    assert_eq!(parent.editor().history_state(), history);
    assert!(parent.can_redo());
}

#[test]
fn copied_call_rejects_replacement_port_after_redo_of_local_removal() {
    let CopiedCallAfterLocalRemoval {
        mut parent,
        retained,
        steps,
        local,
        removed,
    } = copied_call_after_local_removal();
    let mapped = content(&parent);

    for _ in 0..2 {
        for _ in 0..3 {
            parent.dispatch(Command::Undo).unwrap();
        }
        assert_eq!(content(&parent), local);
        parent.redo().unwrap();
        assert_eq!(content(&parent), removed);

        let before = parent.to_bytes().unwrap();
        let mut reopened = parent.open_subflow(&id("tidy")).unwrap();
        let child_before = reopened.to_bytes().unwrap();
        assert_eq!(
            reopened.dispatch(declare_input_x(&reopened, "Replacement")),
            Err(EditError::InvalidId)
        );
        assert_eq!(reopened.to_bytes().unwrap(), child_before);
        assert_eq!(
            apply_subflow(&mut parent, &retained),
            Err(EditError::InvalidId)
        );
        assert!(paste_call(&mut parent, steps.clone()).is_err());
        assert_eq!(parent.to_bytes().unwrap(), before);

        parent.redo().unwrap();
        parent.redo().unwrap();
        assert_eq!(content(&parent), mapped);
    }
    paste_call(&mut parent, steps).unwrap();
    assert_eq!(
        content(&parent)["body"][1]["inputs"]["x"],
        json!({"kind":"variable","id":"source"})
    );
}

fn declare_text(draft: &WorkflowDraft, key: &str) -> Command {
    Command::DeclareWorkflowInput {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        variable: Variable {
            id: id(key),
            name: key.into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        },
    }
}

#[test]
fn remapped_call_rejects_a_replacement_even_with_identical_fields() {
    let mut draft = call_draft();
    draft.dispatch(declare_text(&draft, "b")).unwrap();
    let steps = draft.copy_steps(&[], &[id("call")]).unwrap();
    let mapped = steps.reading(&id("source"), &id("b")).unwrap();
    let before = content(&draft);
    paste_call(&mut draft, mapped.clone()).unwrap();
    for port in ["first", "second"] {
        assert_eq!(content(&draft)["body"][1]["inputs"][port]["id"], "b");
    }
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), before);

    let revision = draft.editor().document().revision();
    draft.dispatch(remove("flow", revision, "b")).unwrap();
    assert_eq!(
        draft.dispatch(declare_text(&draft, "b")),
        Err(EditError::InvalidId)
    );
    draft.dispatch(Command::Undo).unwrap();
    // Undo the declaration itself. Unlike explicit removal this frees the ID.
    draft.dispatch(Command::Undo).unwrap();
    draft.dispatch(declare_text(&draft, "b")).unwrap();
    assert_eq!(content(&draft), before);
    let bytes = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        paste_call(&mut draft, mapped),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().history_state(), history);
    paste_call(&mut draft, steps).unwrap();
}

#[test]
fn remapped_call_only_depends_on_the_final_argument() {
    let mut draft = call_draft();
    draft.dispatch(declare_text(&draft, "b")).unwrap();
    draft.dispatch(declare_text(&draft, "a")).unwrap();
    draft
        .dispatch(Command::SetCall {
            workflow: id("flow"),
            revision: draft.editor().document().revision(),
            node_id: id("call"),
            inputs: [
                (id("first"), Input::Variable(id("a"))),
                (id("second"), Input::Variable(id("a"))),
            ]
            .into(),
            outputs: [(id("out"), id("dest"))].into(),
        })
        .unwrap();
    let steps = draft.copy_steps(&[], &[id("call")]).unwrap();
    let mapped = steps.reading(&id("a"), &id("b")).unwrap();
    let again = mapped.reading(&id("b"), &id("source")).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    let before = content(&draft);
    paste_call(&mut draft, mapped).unwrap();
    assert_eq!(content(&draft)["body"][1]["inputs"]["first"]["id"], "b");
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), before);
    draft.dispatch(Command::Undo).unwrap();
    paste_call(&mut draft, again).unwrap();
    assert_eq!(
        content(&draft)["body"][1]["inputs"]["first"]["id"],
        "source"
    );
}

#[test]
fn repeated_call_parts_follow_the_final_source_and_original_port_across_undo() {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child.dispatch(declare_input_x(&child, "Original")).unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    child.dispatch(Command::Undo).unwrap();
    child
        .dispatch(declare_input_x(&child, "Replacement"))
        .unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    parent.dispatch(declare_text(&parent, "b")).unwrap();
    parent.dispatch(declare_text(&parent, "a")).unwrap();
    map_call_with(
        &mut parent,
        Input::TextParts(vec![
            MessagePart::Text(id("a")),
            MessagePart::Literal("{a}".into()),
            MessagePart::Integer(id("unused")),
            MessagePart::Text(id("a")),
        ]),
    );
    let steps = parent.copy_steps(&[], &[id("call")]).unwrap();
    let mapped = steps.reading(&id("a"), &id("b")).unwrap();
    let again = mapped.reading(&id("b"), &id("source")).unwrap();

    // Undo SetCall and both declarations, then restore the older port with the same ID.
    for _ in 0..4 {
        parent.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(
        paste_call(&mut parent, again.clone()),
        Err(EditError::InvalidBinding)
    );
    parent.redo().unwrap();
    parent.dispatch(declare_text(&parent, "b")).unwrap();
    // The new b has identical fields but a different declaration identity.
    assert_eq!(
        paste_call(&mut parent, mapped),
        Err(EditError::InvalidBinding)
    );
    paste_call(&mut parent, again).unwrap();
    assert_eq!(
        content(&parent)["body"][1]["inputs"]["x"],
        json!({"kind":"text_parts","parts":[
            {"kind":"text","id":"source"},{"kind":"literal","value":"{a}"},
            {"kind":"integer","id":"unused"},{"kind":"text","id":"source"}
        ]})
    );
}

#[test]
fn copied_call_keeps_its_caller_input_only_on_redo() {
    for binding in [
        Input::Variable(id("x")),
        Input::TextParts(vec![
            MessagePart::Text(id("source")),
            MessagePart::Literal(" / ".into()),
            MessagePart::Text(id("x")),
        ]),
    ] {
        check_copied_caller_input(binding);
    }
}

fn check_copied_caller_input(binding: Input) {
    let mut draft = call_draft();
    let declare = |revision, name: &str| Command::DeclareWorkflowInput {
        workflow: id("flow"),
        revision,
        variable: Variable {
            id: id("x"),
            name: name.into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        },
    };
    draft.dispatch(declare(1, "Original")).unwrap();
    draft
        .dispatch(Command::SetCall {
            workflow: id("flow"),
            revision: draft.editor().document().revision(),
            node_id: id("call"),
            inputs: [
                (id("first"), binding),
                (id("second"), Input::Variable(id("source"))),
            ]
            .into(),
            outputs: [(id("out"), id("dest"))].into(),
        })
        .unwrap();
    assert_eq!(
        draft.editor().document().input_used_by(&id("x")),
        Some(vec![&id("call")])
    );
    assert_eq!(
        draft.dispatch(remove("flow", draft.editor().document().revision(), "x")),
        Err(EditError::InvalidBinding)
    );
    let steps = draft.copy_steps(&[], &[id("call")]).unwrap();
    let original = content(&draft);
    for _ in 0..2 {
        draft.dispatch(Command::Undo).unwrap();
        draft.dispatch(Command::Undo).unwrap();
        let replacement = draft.dispatch(declare(draft.editor().document().revision(), "Other"));
        let paste = paste_call(&mut draft, steps.clone());
        assert!(paste.is_err(), "copied call inherited a replacement input");
        assert_eq!(replacement, Err(EditError::InvalidId));
        draft.redo().unwrap();
        draft.redo().unwrap();
        assert_eq!(content(&draft), original);
    }
    paste_call(&mut draft, steps).unwrap();
    assert_eq!(
        content(&draft)["body"][1]["inputs"]["first"],
        original["body"][0]["inputs"]["first"]
    );
}

#[test]
fn copied_output_can_replay_but_not_replace_a_restored_local() {
    let mut parent = call_draft();
    let map = |parent: &mut WorkflowDraft, mapped: bool| {
        parent
            .dispatch(Command::SetCall {
                workflow: id("flow"),
                revision: parent.editor().document().revision(),
                node_id: id("call"),
                inputs: [
                    (id("first"), Input::Variable(id("source"))),
                    (id("second"), Input::Variable(id("source"))),
                ]
                .into(),
                outputs: if mapped {
                    [(id("out"), id("dest"))].into()
                } else {
                    Default::default()
                },
            })
            .unwrap();
    };
    map(&mut parent, false);
    let retained = parent.open_subflow(&id("tidy")).unwrap();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child
        .dispatch(remove_output(
            "tidy",
            child.editor().document().revision(),
            "out",
        ))
        .unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    let local = content(&parent);
    assert_eq!(local["subflows"][0]["variables"][2]["scope"], "local");

    // Before copying, the same ID can become an output again in one Apply.
    apply_subflow(&mut parent, &retained).unwrap();
    map(&mut parent, true);
    let steps = parent.copy_steps(&[], &[id("call")]).unwrap();
    let mapped = content(&parent);
    for _ in 0..2 {
        parent.dispatch(Command::Undo).unwrap();
        parent.dispatch(Command::Undo).unwrap();
        assert_eq!(content(&parent), local);
        let before = parent.to_bytes().unwrap();
        let history = parent.editor().history_state();
        assert!(parent
            .would_take(Command::SetSubflows {
                workflow: id("flow"),
                revision: parent.editor().document().revision(),
                subflows: vec![retained.as_subflow()],
            })
            .is_err());
        assert_eq!(
            apply_subflow(&mut parent, &retained),
            Err(EditError::InvalidId)
        );
        assert!(paste_call(&mut parent, steps.clone()).is_err());
        assert_eq!(parent.to_bytes().unwrap(), before);
        assert_eq!(parent.editor().history_state(), history);
        parent.redo().unwrap();
        parent.redo().unwrap();
        assert_eq!(content(&parent), mapped);
    }
    paste_call(&mut parent, steps).unwrap();
    assert_eq!(content(&parent)["body"][1]["outputs"]["out"], "copy_dest");
}

#[test]
fn retained_child_cannot_replace_a_still_present_copied_port() {
    let (mut parent, mut child, steps) = copied_call_with_new_port();
    let mapped = content(&parent);
    parent.dispatch(Command::Undo).unwrap();
    child.dispatch(Command::Undo).unwrap();
    child
        .dispatch(declare_input_x(&child, "Replacement"))
        .unwrap();
    let before = parent.to_bytes().unwrap();
    let command = Command::SetSubflows {
        workflow: id("flow"),
        revision: parent.editor().document().revision(),
        subflows: vec![child.as_subflow()],
    };
    let preview = parent.would_take(command.clone());
    let applied = parent.dispatch(command);
    if applied.is_ok() {
        assert!(
            paste_call(&mut parent, steps.clone()).is_err(),
            "copied Call bound to replacement Input x"
        );
    }
    assert!(preview.is_err());
    assert_eq!(applied, Err(EditError::InvalidId));
    assert_eq!(parent.to_bytes().unwrap(), before);
    parent.redo().unwrap();
    assert_eq!(content(&parent), mapped);
    paste_call(&mut parent, steps).unwrap();
}

#[test]
fn deleted_loop_item_cannot_become_a_copied_calls_workflow_input() {
    let mut flow = content(&call_draft());
    flow["revision"] = json!(1);
    let variables = flow["variables"].as_array_mut().unwrap();
    variables.push(json!({"id":"parts","name":"Parts","type":"List","scope":"local"}));
    variables.push(json!({"id":"input_2","name":"Item","type":"Text","scope":"local"}));
    let mut call = flow["body"][0].take();
    call["inputs"]["first"]["id"] = json!("input_2");
    let text = |s: &str| json!({"kind":"literal","value":{"type":"Text","value":s}});
    flow["body"] = json!([
        {"kind":"action","id":"split","action":"text.split","version":1,
         "inputs":{"text":text("a,b"),"delimiter":text(",")},"outputs":{"parts":"parts"}},
        {"kind":"for_each","id":"each","items":"parts","item":"input_2","body":[call]}
    ]);
    let OpenedWorkflow::Editable(mut draft) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
    else {
        panic!("editable loop")
    };
    let steps = draft.copy_steps(&[], &[id("call")]).unwrap();
    let original = content(&draft);
    draft
        .dispatch_step_edit(Command::DeleteSteps {
            workflow: id("flow"),
            revision: 1,
            scope: vec![],
            nodes: vec![id("each")],
        })
        .unwrap();
    for _ in 0..2 {
        let before = draft.to_bytes().unwrap();
        let replacement = draft.dispatch(Command::DeclareWorkflowInput {
            workflow: id("flow"),
            revision: draft.editor().document().revision(),
            variable: Variable {
                id: id("input_2"),
                name: "Replacement".into(),
                ty: Scalar::Text,
                scope: Scope::Input,
            },
        });
        assert!(
            paste_call(&mut draft, steps.clone()).is_err(),
            "copied Call bound to replacement of deleted loop item"
        );
        assert_eq!(replacement, Err(EditError::InvalidId));
        assert_eq!(draft.to_bytes().unwrap(), before);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(content(&draft), original);
        draft.redo().unwrap();
    }
}

#[test]
fn copied_port_survives_child_redo_and_rename() {
    let (mut parent, mut child, steps) = copied_call_with_new_port();
    parent.dispatch(Command::Undo).unwrap();
    child.dispatch(Command::Undo).unwrap();
    child.redo().unwrap();
    child
        .dispatch(Command::RenameVariable {
            workflow: id("tidy"),
            revision: child.editor().document().revision(),
            variable: id("x"),
            name: "Renamed".into(),
        })
        .unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    parent.dispatch(Command::Undo).unwrap();
    parent.redo().unwrap();
    paste_call(&mut parent, steps).unwrap();
}

#[test]
fn undo_of_an_earlier_replacement_cannot_retarget_a_later_copy() {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child.dispatch(declare_input_x(&child, "Original")).unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    child.dispatch(Command::Undo).unwrap();
    child
        .dispatch(declare_input_x(&child, "Replacement"))
        .unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    let steps = map_and_copy_call(&mut parent);
    parent.dispatch(Command::Undo).unwrap();
    parent.dispatch(Command::Undo).unwrap();
    assert!(paste_call(&mut parent, steps.clone()).is_err());
    parent.redo().unwrap();
    parent.redo().unwrap();
    paste_call(&mut parent, steps).unwrap();
}

#[test]
fn live_mapping_rejects_redeclared_port_without_copy() {
    let mut parent = call_draft();
    let mut child = parent.open_subflow(&id("tidy")).unwrap();
    child.dispatch(declare_input_x(&child, "Original")).unwrap();
    apply_subflow(&mut parent, &child).unwrap();
    map_call(&mut parent);
    child.dispatch(Command::Undo).unwrap();
    child
        .dispatch(declare_input_x(&child, "Replacement"))
        .unwrap();
    let before = parent.to_bytes().unwrap();
    let command = Command::SetSubflows {
        workflow: id("flow"),
        revision: parent.editor().document().revision(),
        subflows: vec![child.as_subflow()],
    };
    let preview = parent.would_take(command.clone());
    assert_eq!(parent.dispatch(command), Err(EditError::InvalidId));
    assert!(preview.is_err());
    assert_eq!(parent.to_bytes().unwrap(), before);
}

fn replace_loop_item() -> WorkflowDraft {
    let text = |s: &str| json!({"kind":"literal","value":{"type":"Text","value":s}});
    let wire = json!({
        "schema_version":1,"workflow_id":"steps","name":"Steps","revision":1,
        "resources":[],"layout":{"positions":{}},
        "variables":[{"id":"parts","name":"Parts","type":"List","scope":"local"},
                     {"id":"input_2","name":"Item","type":"Text","scope":"local"}],
        "body":[{"kind":"action","id":"split","action":"text.split","version":1,
                 "inputs":{"text":text("a,b"),"delimiter":text(",")},"outputs":{"parts":"parts"}},
                {"kind":"for_each","id":"each","items":"parts","item":"input_2","body":[
                    {"kind":"call","version":1,"id":"call","subflow":"tidy",
                     "inputs":{"first":{"kind":"variable","id":"input_2"}},"outputs":{}}]}],
        "subflows":[{"id":"tidy","name":"Tidy","layout":{"positions":{}},
            "variables":[{"id":"first","name":"First","type":"Text","scope":"input"}],"body":[]}]
    });
    let OpenedWorkflow::Editable(mut flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable loop")
    };

    flow.dispatch_step_edit(Command::DeleteSteps {
        workflow: id("steps"),
        revision: 1,
        scope: vec![],
        nodes: vec![id("each")],
    })
    .unwrap();
    flow.dispatch(Command::DeclareWorkflowInput {
        workflow: id("steps"),
        revision: 2,
        variable: Variable {
            id: id("input_2"),
            name: "Replacement".into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        },
    })
    .unwrap();
    flow
}

fn paste_loop_call(
    flow: &mut WorkflowDraft,
    steps: lensweft_editor::CopiedSteps,
    inside: bool,
) -> Result<(), EditError> {
    let slot = lensweft_editor::InsertionSlot {
        workflow: id("steps"),
        revision: flow.editor().document().revision(),
        scope: if inside {
            vec![lensweft_editor::BranchStep {
                parent: id("each"),
                branch: lensweft_editor::Branch::Body,
            }]
        } else {
            vec![]
        },
        left: if inside {
            Some(id("call"))
        } else {
            flow.editor()
                .document()
                .body()
                .last()
                .map(|node| node.id().clone())
        },
        right: None,
    };
    let command = Command::InsertSteps {
        slot,
        steps: Box::new(steps),
        nodes: vec![(id("call"), id("copy"))],
        locals: vec![],
    };
    let before = flow.to_bytes().unwrap();
    let history = flow.editor().history_state();
    let preview = flow.would_take(command.clone());
    let applied = flow.dispatch_step_edit(command);
    assert_eq!(preview, applied);
    if applied.is_err() {
        assert_eq!(flow.to_bytes().unwrap(), before);
        assert_eq!(flow.editor().history_state(), history);
    }
    applied.map_err(Into::into)
}

#[test]
fn undo_cannot_retarget_copied_argument_to_earlier_loop_item() {
    let mut flow = replace_loop_item();
    flow.dispatch(Command::InsertCall {
        slot: lensweft_editor::InsertionSlot {
            workflow: id("steps"),
            revision: 3,
            scope: vec![],
            left: Some(id("split")),
            right: None,
        },
        node_id: id("call"),
        subflow: id("tidy"),
        inputs: [(id("first"), Input::Variable(id("input_2")))].into(),
        outputs: [].into(),
    })
    .unwrap();
    let steps = flow.copy_steps(&[], &[id("call")]).unwrap();
    for _ in 0..3 {
        flow.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(
        paste_loop_call(&mut flow, steps.clone(), true),
        Err(EditError::InvalidBinding)
    );
    for _ in 0..3 {
        flow.redo().unwrap();
    }
    paste_loop_call(&mut flow, steps, false).unwrap();
}

#[test]
fn copy_between_undo_and_redo_preserves_exact_declaration_replay() {
    let mut flow = replace_loop_item();
    let replaced = content(&flow);
    for _ in 0..2 {
        flow.dispatch(Command::Undo).unwrap();
    }
    let steps = flow.copy_steps(&[], &[id("call")]).unwrap();
    flow.redo().unwrap();
    flow.redo().unwrap();
    assert_eq!(content(&flow), replaced);
    assert_eq!(
        paste_loop_call(&mut flow, steps.clone(), false),
        Err(EditError::InvalidBinding)
    );
    for _ in 0..2 {
        flow.dispatch(Command::Undo).unwrap();
    }
    paste_loop_call(&mut flow, steps, true).unwrap();
}

#[test]
fn port_callers_follow_direct_mappings_in_root_and_nested_sibling_arms() {
    use lensweft_editor::{
        PortCaller,
        SubflowPort::{Input, Output},
    };

    let mut flow = content(&call_draft());
    flow["revision"] = json!(1);
    let literal = json!({"kind":"literal","value":{"type":"Text","value":"private"}});
    let call = |step: &str| {
        json!({"id":step,"kind":"call","version":1,"subflow":"tidy",
        "inputs":{"first":literal},"outputs":{}})
    };
    flow["body"] = json!([
        call("z"),
        {"id":"gate","kind":"if","condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
         "then":[{"id":"a","kind":"call","version":1,"subflow":"tidy",
            "inputs":{"first":{"kind":"text_parts","parts":[
                {"kind":"text","id":"source"},{"kind":"literal","value":"private"},
                {"kind":"text","id":"source"}]}},"outputs":{"out":"dest"}}],
         "else":[call("b")]},
        {"id":"indirect","kind":"call","version":1,"subflow":"sibling",
         "inputs":{"other":literal},"outputs":{}}
    ]);
    flow["subflows"].as_array_mut().unwrap().push(json!({
        "id":"sibling","name":"Sibling","layout":{"positions":{}},
        "variables":[{"id":"other","name":"First","type":"Text","scope":"input"},
                     {"id":"result","name":"Result","type":"Text","scope":"local"}],
        "body":[{"id":"branch","kind":"if","condition":{"kind":"literal","value":{"type":"Boolean","value":false}},
            "then":[],"else":[call("nested"),
                {"id":"return","kind":"call","version":1,"subflow":"tidy",
                 "inputs":{},"outputs":{"out":"result"}}]}]
    }));
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
    else {
        panic!("editable workflow")
    };
    let before = draft.to_bytes().unwrap();
    let doc = draft.editor().document();
    let site = |workflow, step| PortCaller {
        workflow: id(workflow),
        step: id(step),
    };
    let tidy = id("tidy");
    let first = id("first");
    assert_eq!(
        doc.subflow_port_callers(&tidy, Input(&first)).unwrap(),
        [
            site("flow", "z"),
            site("flow", "a"),
            site("flow", "b"),
            site("sibling", "nested")
        ]
    );
    assert_eq!(
        doc.subflow_port_callers(&tidy, Output(&id("out"))).unwrap(),
        [site("flow", "a"), site("sibling", "return")]
    );
    assert_eq!(
        doc.subflow_port_callers(&tidy, Input(&id("second"))),
        Some(vec![])
    );
    assert_eq!(doc.subflow_port_callers(&tidy, Output(&first)), None);
    assert_eq!(doc.subflow_port_callers(&tidy, Input(&id("missing"))), None);
    assert_eq!(
        doc.subflow_port_callers(&id("missing"), Input(&first)),
        None
    );
    assert_eq!(
        doc.subflow_port_callers(&id("sibling"), Input(&first)),
        None
    );
    assert_eq!(
        doc.subflow_port_callers(&id("sibling"), Output(&id("result"))),
        None
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn port_callers_reflect_unmapping_undo_and_reopen() {
    use lensweft_editor::{PortCaller, SubflowPort};
    let mut draft = call_draft();
    let callers = |draft: &WorkflowDraft| {
        draft
            .editor()
            .document()
            .subflow_port_callers(&id("tidy"), SubflowPort::Output(&id("out")))
    };
    let mapped = Some(vec![PortCaller {
        workflow: id("flow"),
        step: id("call"),
    }]);
    assert_eq!(callers(&draft), mapped);
    draft
        .dispatch(Command::SetCall {
            workflow: id("flow"),
            revision: 1,
            node_id: id("call"),
            inputs: [(id("first"), Input::Variable(id("source")))].into(),
            outputs: Default::default(),
        })
        .unwrap();
    assert_eq!(callers(&draft), Some(vec![]));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(callers(&draft), mapped);
    let OpenedWorkflow::Editable(back) = decode(&draft.to_bytes().unwrap()).unwrap() else {
        panic!("editable workflow")
    };
    assert_eq!(callers(&back), mapped);
}
