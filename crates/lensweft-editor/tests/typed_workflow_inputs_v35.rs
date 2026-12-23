//! V35 exact Boolean/Integer declaration command, not a generic input grant.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Command, EditError, EditorSession, Id, IfV2Condition, IfV2Target,
    Input, InsertionSlot, Node, Scalar, Scope, Variable, WorkflowDocument, WORKFLOW_INPUT_TYPES,
};
use serde_json::{json, Value};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}
fn variable(raw: &str, name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(raw),
        name: name.into(),
        ty,
        scope,
    }
}
fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "typed authoring",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("workflow"),
                7,
                vec![],
                vec![
                    variable("flag", "Flag", Scalar::Boolean, Scope::Local),
                    variable("result", "Result", Scalar::Boolean, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    )
}
fn declare(doc: &WorkflowDocument, variable: Variable) -> Command {
    Command::DeclareWorkflowInput {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        variable,
    }
}
fn root_slot(draft: &WorkflowDraft) -> InsertionSlot {
    let doc = draft.editor().document();
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: doc.body().last().map(|node| node.id().clone()),
        right: None,
    }
}
fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}
fn assert_refused(draft: &mut WorkflowDraft, command: Command, expected: EditError) {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    assert_eq!(draft.dispatch(command), Err(expected));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
}

#[test]
fn declared_boolean_and_integer_author_one_real_typed_if_workflow_and_roundtrip() {
    assert_eq!(
        WORKFLOW_INPUT_TYPES,
        [
            Scalar::Text,
            Scalar::FilePath,
            Scalar::DataTable,
            Scalar::Record,
            Scalar::Boolean,
            Scalar::Integer,
            Scalar::Date
        ]
    );
    let mut draft = draft();
    let original = wire(&draft);
    let bool_source = variable("boolean_input", "Điều kiện", Scalar::Boolean, Scope::Input);
    let int_source = variable("integer_input", "Số nguyên", Scalar::Integer, Scope::Input);
    for declaration in [bool_source.clone(), int_source.clone()] {
        draft
            .dispatch(declare(draft.editor().document(), declaration))
            .unwrap();
    }
    assert_eq!(
        wire(&draft)["variables"][2],
        json!({"id":"boolean_input","name":"Điều kiện","type":"Boolean","scope":"input"})
    );
    assert_eq!(
        wire(&draft)["variables"][3],
        json!({"id":"integer_input","name":"Số nguyên","type":"Integer","scope":"input"})
    );
    let declarations = wire(&draft);
    let declaration_history = draft.editor().history_state();
    assert_eq!(draft.editor().undo_depth(), 2);
    let compare = Action::catalog(
        "text.compare",
        1,
        Bindings {
            inputs: [
                ("left".into(), Input::Text("Đơn".into())),
                ("right".into(), Input::Text("đơn".into())),
                ("operator".into(), Input::Text("ne".into())),
            ]
            .into(),
            outputs: [("result".into(), id("flag"))].into(),
        },
    )
    .unwrap();
    draft
        .dispatch(Command::InsertAction {
            slot: root_slot(&draft),
            node_id: id("compare"),
            action: compare,
        })
        .unwrap();
    let coordinate = root_slot(&draft);
    assert_eq!(
        draft
            .editor()
            .if_v2_sources(IfV2Target::Insert(&coordinate))
            .unwrap(),
        vec![&id("flag"), &bool_source.id]
    );
    // The declared Boolean Workflow Input is already available. It remains a
    // distinct scope from the previous producer's candidate projection.
    draft
        .dispatch(Command::InsertIfV2 {
            slot: coordinate,
            node_id: id("if_input"),
            condition: IfV2Condition::Variable(bool_source.id.clone()),
        })
        .unwrap();
    draft
        .dispatch(Command::InsertIfV2 {
            slot: root_slot(&draft),
            node_id: id("if_prior"),
            condition: IfV2Condition::Variable(id("flag")),
        })
        .unwrap();
    let before_save = draft.to_bytes().unwrap();
    let exact = wire(&draft);
    assert_eq!(exact["body"][0]["action"], "text.compare");
    assert_eq!(exact["body"][0]["outputs"]["result"], "flag");
    assert_eq!(exact["body"][1]["version"], 2);
    assert_eq!(
        exact["body"][1]["condition"],
        json!({"kind":"variable","id":"boolean_input"})
    );
    assert_eq!(
        exact["body"][2]["condition"],
        json!({"kind":"variable","id":"flag"})
    );
    let OpenedWorkflow::Editable(reopened) = decode(&before_save).unwrap() else {
        panic!("exact typed declaration workflow must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), before_save);
    assert_eq!(reopened.editor().document(), draft.editor().document());
    // Refusing an Integer condition may not modify the prior saved content.
    let doc = draft.editor().document();
    let edit = Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: id("if_input"),
        binding: Binding::ConditionV2(IfV2Condition::Variable(int_source.id.clone())),
    };
    assert_refused(&mut draft, edit, EditError::InvalidScope);
    assert_eq!(draft.editor().undo_depth(), 5);
    for _ in 0..3 {
        draft.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(wire(&draft)["variables"], declarations["variables"]);
    assert_eq!(draft.editor().history_state(), declaration_history);
    assert!(draft.editor().document().body().is_empty());
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(
        draft.editor().document().variables().last(),
        Some(&bool_source)
    );
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&draft)["variables"], original["variables"]);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn declaration_reuses_exact_guard_and_does_not_unlock_other_scopes_or_types() {
    let mut draft = draft();
    let new_input = || variable("input", "Input", Scalar::Integer, Scope::Input);
    let command = declare(draft.editor().document(), new_input());
    draft.dispatch(command.clone()).unwrap();
    assert_refused(
        &mut draft,
        command,
        EditError::StaleRevision {
            expected: 7,
            actual: 8,
        },
    );
    let command = declare(draft.editor().document(), new_input());
    assert_refused(&mut draft, command, EditError::InvalidId);
    let command = declare(
        draft.editor().document(),
        variable("other", "INPUT", Scalar::Boolean, Scope::Input),
    );
    assert_refused(&mut draft, command, EditError::InvalidVariableName);
    let command = declare(
        draft.editor().document(),
        variable("workflow", "Collision", Scalar::Boolean, Scope::Input),
    );
    assert_refused(&mut draft, command, EditError::InvalidId);
    let command = Command::DeclareWorkflowInput {
        workflow: id("another"),
        revision: 8,
        variable: variable("other", "Other", Scalar::Boolean, Scope::Input),
    };
    assert_refused(&mut draft, command, EditError::WrongWorkflow);
    for scope in [Scope::Local, Scope::Output] {
        let command = declare(
            draft.editor().document(),
            variable("bad", "Bad", Scalar::Boolean, scope),
        );
        assert_refused(&mut draft, command, EditError::InvalidScope);
    }
    for ty in [
        Scalar::FolderPath,
        Scalar::Json,
        Scalar::List,
        Scalar::ExcelSession,
    ] {
        let command = declare(
            draft.editor().document(),
            variable("bad", "Bad", ty, Scope::Input),
        );
        assert_refused(&mut draft, command, EditError::InvalidBinding);
    }
    let mut invalid_wire = wire(&draft);
    for spelling in ["Decimal", "DateTime"] {
        invalid_wire["variables"][2]["type"] = json!(spelling);
        assert!(!matches!(
            decode(&serde_json::to_vec(&invalid_wire).unwrap()),
            Ok(OpenedWorkflow::Editable(_))
        ));
    }
}

#[test]
fn new_scalar_declaration_preflights_wire_in_both_editor_and_draft() {
    for ty in [Scalar::Boolean, Scalar::Integer, Scalar::Date] {
        let too_large = variable("input", &"a".repeat(MAX_WORKFLOW_BYTES), ty, Scope::Input);
        let mut draft = draft();
        let command = declare(draft.editor().document(), too_large.clone());
        assert_refused(&mut draft, command, EditError::InvalidBinding);
        let doc = draft.editor().document().clone();
        let mut editor = EditorSession::new(doc.clone());
        let command = declare(&doc, too_large);
        assert_eq!(editor.dispatch(command), Err(EditError::InvalidBinding));
        assert_eq!(editor.document(), &doc);
        assert_eq!(editor.undo_depth(), 0);
        assert!(!editor
            .document()
            .body()
            .iter()
            .any(|node| matches!(node, Node::IfV2 { .. })));
    }
}

#[test]
fn structural_edits_keep_a_declared_boolean_input_bound_across_save_open_and_undo() {
    let mut draft = draft();
    draft
        .dispatch(declare(
            draft.editor().document(),
            variable("boolean_input", "Điều kiện", Scalar::Boolean, Scope::Input),
        ))
        .unwrap();
    for (node_id, condition) in [
        ("input_if", IfV2Condition::Variable(id("boolean_input"))),
        ("literal_if", IfV2Condition::Literal(false)),
    ] {
        draft
            .dispatch(Command::InsertIfV2 {
                slot: root_slot(&draft),
                node_id: id(node_id),
                condition,
            })
            .unwrap();
    }
    let before = wire(&draft);
    let before_depth = draft.editor().undo_depth();
    draft
        .dispatch(Command::MoveIfV2 {
            slot: root_slot(&draft),
            node_id: id("input_if"),
        })
        .unwrap();
    draft
        .duplicate_metadata_free_if_v2(
            root_slot(&draft),
            &id("input_if"),
            &[(id("input_if"), id("input_copy"))],
        )
        .unwrap();
    let duplicate = wire(&draft);
    assert_eq!(duplicate["body"][0]["id"], "literal_if");
    assert_eq!(duplicate["body"][1]["id"], "input_if");
    assert_eq!(duplicate["body"][2]["id"], "input_copy");
    assert_eq!(
        duplicate["body"][1]["condition"],
        before["body"][0]["condition"]
    );
    assert_eq!(
        duplicate["body"][2]["condition"],
        before["body"][0]["condition"]
    );
    assert_eq!(duplicate["variables"], before["variables"]);
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("both copied and original typed references must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    let current = draft.editor().document();
    draft
        .dispatch(Command::DeleteIfV2 {
            workflow: current.id().clone(),
            revision: current.revision(),
            scope: vec![],
            node_id: id("input_copy"),
        })
        .unwrap();
    assert_eq!(wire(&draft)["body"].as_array().unwrap().len(), 2);
    assert_eq!(wire(&draft)["variables"], before["variables"]);
    assert_eq!(draft.editor().undo_depth(), before_depth + 3);
    for _ in 0..3 {
        draft.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(wire(&draft)["body"], before["body"]);
    assert_eq!(wire(&draft)["variables"], before["variables"]);
    assert_eq!(draft.editor().undo_depth(), before_depth);
}
