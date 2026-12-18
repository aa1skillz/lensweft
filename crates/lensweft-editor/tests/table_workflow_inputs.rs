//! Shared tabular authoring declarations, without reading values or running steps.

use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, Node, Scalar,
    Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn variable(key: &str, label: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(key),
        name: label.into(),
        scope,
        ty,
    }
}

fn action(name: &str, kind: &str, record_field: &str, output: (&str, &str)) -> Node {
    Node::Action {
        id: id(name),
        action: Action::catalog(
            kind,
            1,
            Bindings {
                inputs: [
                    ("table".into(), Input::Variable(id("source_table"))),
                    (record_field.into(), Input::Variable(id("source_record"))),
                ]
                .into(),
                outputs: [(output.0.into(), id(output.1))].into(),
            },
        )
        .unwrap(),
    }
}

fn draft() -> WorkflowDraft {
    let nodes = vec![
        action(
            "map",
            "data.map_columns",
            "mapping",
            ("table", "mapped_table"),
        ),
        action("lookup", "data.lookup", "key", ("record", "lookup_result")),
    ];
    // An imported draft may contain identical display names. Stable IDs,
    // direction and type, never the display name, determine eligibility.
    let variables = vec![
        variable("source_table", "Shared", Scalar::DataTable, Scope::Input),
        variable("source_record", "Shared", Scalar::Record, Scope::Input),
        variable("mapped_table", "Shared", Scalar::DataTable, Scope::Output),
        variable("lookup_result", "Shared", Scalar::Record, Scope::Local),
    ];
    WorkflowDraft::new(
        "n",
        EditorSession::new(
            WorkflowDocument::with_variables(id("tabular"), 7, nodes, variables).unwrap(),
        ),
    )
}

fn declare(revision: u64, ty: Scalar) -> Command {
    Command::DeclareWorkflowInput {
        workflow: id("tabular"),
        revision,
        variable: variable("new_source", "New source", ty, Scope::Input),
    }
}

fn rebind(revision: u64, node: &str, action: &str, field: &str, source: &str) -> Command {
    Command::SetBinding {
        workflow: id("tabular"),
        revision,
        node_id: id(node),
        binding: Binding::Field {
            action: action.into(),
            version: 1,
            change: Change::Input {
                key: field.into(),
                value: Some(Input::Variable(id(source))),
            },
        },
    }
}

fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

#[test]
fn table_workflow_input_declaration_refuses_wire_overflow_without_changing_history() {
    let seed = draft();
    let mut full = wire(&seed);
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&full).unwrap().len();
    full["name"] = json!("n".repeat(padding + 1));
    let bytes = serde_json::to_vec(&full).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);

    for ty in [Scalar::DataTable, Scalar::Record] {
        let OpenedWorkflow::Editable(mut draft) = decode(&bytes).unwrap() else {
            panic!("byte-exact compact draft must remain editable");
        };
        assert_eq!(draft.to_bytes().unwrap(), bytes);
        let history = draft.editor().history_state();
        let result = draft.dispatch(declare(7, ty));
        if result.is_ok() {
            assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
            eprintln!("unguarded declaration made the shared Map and Lookup draft unsavable");
        }
        assert_eq!(result, Err(EditError::InvalidBinding), "{ty:?}");
        assert_eq!(draft.editor().document().revision(), 7);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.to_bytes().unwrap(), bytes);

        let mut bare = EditorSession::new(seed.editor().document().clone());
        bare.dispatch(declare(7, ty)).unwrap();
        assert_eq!(
            bare.document().variables().last().unwrap().id,
            id("new_source")
        );
        assert_eq!(bare.undo_depth(), 1);
    }
}

#[test]
fn shared_tabular_declaration_rebinds_map_and_lookup_only_through_explicit_edits() {
    for (ty, map_field, lookup_field, foreign_source) in [
        (Scalar::DataTable, "table", "table", "mapped_table"),
        (Scalar::Record, "mapping", "key", "lookup_result"),
    ] {
        let mut draft = draft();
        let before = wire(&draft);
        draft.dispatch(declare(7, ty)).unwrap();
        let declared = wire(&draft);
        assert_eq!(declared["body"], before["body"]);
        assert_eq!(draft.editor().undo_depth(), 1);

        let state = draft.editor().history_state();
        assert_eq!(
            draft.dispatch(rebind(
                8,
                "map",
                "data.map_columns",
                map_field,
                foreign_source
            )),
            Err(EditError::InvalidScope)
        );
        assert_eq!(draft.editor().history_state(), state);
        assert_eq!(wire(&draft), declared);

        draft
            .dispatch(rebind(
                8,
                "map",
                "data.map_columns",
                map_field,
                "new_source",
            ))
            .unwrap();
        let map_only = wire(&draft);
        let mut expected = declared.clone();
        expected["revision"] = json!(9);
        expected["body"][0]["inputs"][map_field]["id"] = json!("new_source");
        assert_eq!(map_only, expected);
        assert_eq!(
            draft.dispatch(rebind(
                8,
                "lookup",
                "data.lookup",
                lookup_field,
                "new_source"
            )),
            Err(EditError::StaleRevision {
                expected: 8,
                actual: 9
            })
        );
        assert_eq!(wire(&draft), map_only);

        draft
            .dispatch(rebind(
                9,
                "lookup",
                "data.lookup",
                lookup_field,
                "new_source",
            ))
            .unwrap();
        expected["revision"] = json!(10);
        expected["body"][1]["inputs"][lookup_field]["id"] = json!("new_source");
        assert_eq!(wire(&draft), expected);
        assert_eq!(draft.editor().undo_depth(), 3);

        let bytes = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("the bounded declarations and independent references must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert_eq!(reopened.editor().undo_depth(), 0);

        let mut unfollowed = map_only;
        let mut undeclared_binding = declared;
        let mut original = before;
        for (revision, expected) in [
            (11, &mut unfollowed),
            (12, &mut undeclared_binding),
            (13, &mut original),
        ] {
            draft.dispatch(Command::Undo).unwrap();
            expected["revision"] = json!(revision);
            assert_eq!(wire(&draft), *expected);
        }
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

fn add_local(revision: u64, ty: Scalar) -> Command {
    Command::AddVariable {
        workflow: id("tabular"),
        revision,
        variable: variable("new_destination", "New destination", ty, Scope::Local),
    }
}

#[test]
fn standalone_local_table_or_record_refuses_wire_overflow_without_changing_the_draft() {
    let seed = draft();
    let mut full = wire(&seed);
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&full).unwrap().len();
    full["name"] = json!("n".repeat(padding + 1));
    let bytes = serde_json::to_vec(&full).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);

    for ty in [Scalar::DataTable, Scalar::Record] {
        let OpenedWorkflow::Editable(mut draft) = decode(&bytes).unwrap() else {
            panic!("the exact compact source draft must remain editable");
        };
        assert_eq!(draft.to_bytes().unwrap(), bytes);
        let history = draft.editor().history_state();
        let result = draft.dispatch(add_local(7, ty));
        if result.is_ok() {
            assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
            eprintln!("unguarded Local declaration made the shared Map and Lookup draft unsavable");
        }
        assert_eq!(result, Err(EditError::InvalidBinding), "{ty:?}");
        assert_eq!(draft.editor().document().revision(), 7);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.to_bytes().unwrap(), bytes);

        let mut bare = EditorSession::new(seed.editor().document().clone());
        bare.dispatch(add_local(7, ty)).unwrap();
        assert_eq!(
            bare.document().variables().last().unwrap().id,
            id("new_destination")
        );
        assert_eq!(bare.undo_depth(), 1);
    }
}

#[test]
fn bounded_local_declaration_is_a_writable_destination_not_a_shared_input() {
    for (ty, node, identity, body_index, output) in [
        (Scalar::DataTable, "map", "data.map_columns", 0, "table"),
        (Scalar::Record, "lookup", "data.lookup", 1, "record"),
    ] {
        let mut draft = draft();
        let before = wire(&draft);
        draft.dispatch(add_local(7, ty)).unwrap();
        let declared = wire(&draft);
        assert_eq!(declared["body"], before["body"]);

        // These newly declared writable IDs cannot be read as workflow inputs
        // even when the declared type exactly matches a Map/Lookup input.
        let (map_field, lookup_field) = match ty {
            Scalar::DataTable => ("table", "table"),
            Scalar::Record => ("mapping", "key"),
            _ => unreachable!(),
        };
        let history = draft.editor().history_state();
        for (step, action, key) in [
            ("map", "data.map_columns", map_field),
            ("lookup", "data.lookup", lookup_field),
        ] {
            assert_eq!(
                draft.dispatch(rebind(8, step, action, key, "new_destination")),
                Err(EditError::InvalidScope)
            );
        }
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(wire(&draft), declared);

        draft
            .dispatch(Command::SetBinding {
                workflow: id("tabular"),
                revision: 8,
                node_id: id(node),
                binding: Binding::Field {
                    action: identity.into(),
                    version: 1,
                    change: Change::Output {
                        key: output.into(),
                        value: Some(id("new_destination")),
                    },
                },
            })
            .unwrap();
        let mut expected = declared.clone();
        expected["revision"] = json!(9);
        expected["body"][body_index]["outputs"][output] = json!("new_destination");
        assert_eq!(wire(&draft), expected);
        assert_eq!(draft.editor().undo_depth(), 2);
        let saved = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
            panic!("a bounded Local destination must reopen through the actual v1 codec");
        };
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        assert_eq!(reopened.editor().undo_depth(), 0);

        for (revision, mut previous) in [(10, declared), (11, before)] {
            draft.dispatch(Command::Undo).unwrap();
            previous["revision"] = json!(revision);
            assert_eq!(wire(&draft), previous);
        }
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}
