//! Exact restored #43 inert authoring only. No operand filesystem access.
use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, Id, Input, InsertionSlot, Scalar, Scope, Variable,
};
use serde_json::{json, Value};

mod own_result;

const COPY: &str = "file.copy";
const SOURCE: &str = "  inert/Đo\u{301}t\tA\n  ";
const DESTINATION: &str = "  inert/Đo\u{301}t\tB\n  ";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn wire() -> Value {
    json!({
        "schema_version":1,"workflow_id":"copy_inert","name":"Synthetic",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source_in","name":"Same","type":"FilePath","scope":"input"},
            {"id":"target_in","name":"Same","type":"FilePath","scope":"input"},
            {"id":"path_local","name":"Same","type":"FilePath","scope":"local"},
            {"id":"path_out","name":"Same","type":"FilePath","scope":"output"},
            {"id":"text_in","name":"Same","type":"Text","scope":"input"},
            {"id":"text_out","name":"Same","type":"Text","scope":"output"}
        ],
        "body":[]
    })
}

fn open(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("typed inert copy must reopen as an editable design");
    };
    draft
}

fn seed() -> WorkflowDraft {
    open(&serde_json::to_vec(&wire()).unwrap())
}

fn shape(source: Input, destination: Input, file: &str) -> Bindings {
    Bindings {
        inputs: [
            ("source".into(), source),
            ("destination".into(), destination),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(file))].into(),
    }
}

fn literal(file: &str) -> Bindings {
    shape(
        Input::FilePath(SOURCE.into()),
        Input::FilePath(DESTINATION.into()),
        file,
    )
}

fn exact(bindings: Bindings) -> Action {
    Action::catalog(COPY, 1, bindings).expect("exact previously approved inert File Copy v1")
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("copy_inert"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: slot(7),
        node_id: id("copy"),
        action,
    }
}

fn refuse(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    let error = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
    error
}

#[test]
fn copy_v1_exact_literal_reference_reopen_and_single_undo() {
    assert_eq!(availability(COPY, Some(1)), Availability::Unsupported);
    for (source, source_wire) in [
        (
            Input::FilePath(SOURCE.into()),
            json!({"kind":"literal","value":{"type":"FilePath","value":SOURCE}}),
        ),
        (
            Input::Variable(id("source_in")),
            json!({"kind":"variable","id":"source_in"}),
        ),
    ] {
        for (destination, destination_wire) in [
            (
                Input::FilePath(DESTINATION.into()),
                json!({"kind":"literal","value":{"type":"FilePath","value":DESTINATION}}),
            ),
            (
                Input::Variable(id("target_in")),
                json!({"kind":"variable","id":"target_in"}),
            ),
        ] {
            for result in ["path_local", "path_out"] {
                let mut draft = seed();
                let before: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
                draft
                    .dispatch_with_diagnostic(insert(exact(shape(
                        source.clone(),
                        destination.clone(),
                        result,
                    ))))
                    .unwrap();
                let bytes = draft.to_bytes().unwrap();
                let saved: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(
                    saved["body"][0],
                    json!({
                        "id":"copy","kind":"action","action":COPY,"version":1,
                        "inputs":{"source":source_wire,"destination":destination_wire,"collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}},
                        "outputs":{"file":result}
                    })
                );
                assert_eq!(saved["variables"], before["variables"]);
                assert_eq!(saved["resources"], before["resources"]);
                assert_eq!(open(&bytes).to_bytes().unwrap(), bytes);
                assert_eq!(draft.editor().undo_depth(), 1);
                refuse(
                    &mut draft,
                    Command::SetBinding {
                        workflow: id("copy_inert"),
                        revision: 8,
                        node_id: id("copy"),
                        binding: Binding::Field {
                            action: COPY.into(),
                            version: 1,
                            change: Change::Output {
                                key: "file".into(),
                                value: Some(id(if result == "path_out" {
                                    "path_local"
                                } else {
                                    "path_out"
                                })),
                            },
                        },
                    },
                );
                draft.dispatch(Command::Undo).unwrap();
                assert!(draft.editor().document().body().is_empty());
                assert_eq!(draft.editor().undo_depth(), 0);
            }
        }
    }
}

#[test]
fn copy_v1_rejects_implicit_collision_aliases_and_noncanonical_scope() {
    let _ = exact(literal("path_out"));
    for invalid in [
        None,
        Some(Input::Text("fail_if_exists".into())),
        Some(Input::Text("FAIL".into())),
        Some(Input::Text("replace".into())),
        Some(Input::Variable(id("text_in"))),
    ] {
        let mut b = literal("path_out");
        b.inputs.remove("collision");
        if let Some(value) = invalid {
            b.inputs.insert("collision".into(), value);
        }
        assert!(Action::catalog(COPY, 1, b).is_err());
    }
    for (key, value) in [
        ("source", Input::FilePath(DESTINATION.into())),
        ("source", Input::FilePath(" \t\n ".into())),
        ("source", Input::Text(SOURCE.into())),
        ("source", Input::Variable(id("path_out"))),
        ("destination", Input::Variable(id("path_out"))),
    ] {
        let mut b = literal("path_out");
        b.inputs.insert(key.into(), value);
        assert!(Action::catalog(COPY, 1, b).is_err());
    }
    let same = Input::Variable(id("source_in"));
    assert!(Action::catalog(COPY, 1, shape(same.clone(), same, "path_out")).is_err());
    for (action, version) in [(COPY, 2), ("file.delete", 1), ("file.unzip", 1)] {
        assert!(Action::catalog(action, version, literal("path_out")).is_err());
    }

    let mut draft = seed();
    for invalid in ["source_in", "text_out", "missing"] {
        refuse(&mut draft, insert(exact(literal(invalid))));
    }
    for invalid in ["path_local", "text_in", "missing"] {
        for key in ["source", "destination"] {
            let mut binding = literal("path_out");
            binding
                .inputs
                .insert(key.into(), Input::Variable(id(invalid)));
            refuse(&mut draft, insert(exact(binding)));
        }
    }
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(7),
            node_id: id("copy"),
            action: exact(literal("future")),
            variables: vec![Variable {
                id: id("future"),
                name: "Future".into(),
                ty: Scalar::FilePath,
                scope: Scope::Local,
            }],
        },
    );
    let mut stale = slot(6);
    stale.right = Some(id("retired"));
    refuse(
        &mut draft,
        Command::InsertAction {
            slot: stale,
            node_id: id("copy"),
            action: exact(literal("path_out")),
        },
    );
}

#[test]
fn copy_v1_rejects_unpersistable_new_binding_without_undo_or_revision() {
    let action = exact(literal("path_out"));
    let mut workflow = wire();
    let current = serde_json::to_vec(&workflow).unwrap().len();
    workflow["name"] = "x"
        .repeat(MAX_WORKFLOW_BYTES - current + "Synthetic".len())
        .into();
    let bytes = serde_json::to_vec(&workflow).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let mut draft = open(&bytes);
    assert_eq!(
        refuse(&mut draft, insert(action)),
        DraftEditError::WireTooLarge
    );
}

#[test]
fn transfer_saved_paths_preserve_fail_policy_result_and_exact_undo() {
    // Both separately approved profiles with the same closed directed shapes.
    for action in [COPY, "file.move"] {
        let mut draft = seed();
        let initial = shape(
            Input::FilePath(SOURCE.into()),
            Input::FilePath(DESTINATION.into()),
            "path_local",
        );
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: id("copy_inert"),
                    revision: 7,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: id("copy"),
                action: Action::catalog(action, 1, initial.clone()).unwrap(),
            })
            .unwrap();
        let before = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let edit = |version, revision, key: &str, value| Command::SetBinding {
            workflow: id("copy_inert"),
            revision,
            node_id: id("copy"),
            binding: Binding::Field {
                action: action.into(),
                version,
                change: Change::Input {
                    key: key.into(),
                    value,
                },
            },
        };
        // Existing exact constructor and transaction reject all these without
        // partial changes. The output and closed policy remain read-only.
        for command in [
            edit(1, 7, "source", Some(Input::Variable(id("source_in")))),
            edit(2, 8, "source", Some(Input::Variable(id("source_in")))),
            edit(1, 8, "source", Some(Input::FilePath(DESTINATION.into()))),
            edit(1, 8, "source", Some(Input::FilePath("  ".into()))),
            edit(1, 8, "source", Some(Input::Variable(id("path_local")))),
            edit(1, 8, "source", Some(Input::Variable(id("text_in")))),
            edit(1, 8, "source", None),
            edit(1, 8, "collision", Some(Input::Text("fail".into()))),
            Command::SetBinding {
                workflow: id("copy_inert"),
                revision: 8,
                node_id: id("copy"),
                binding: Binding::Field {
                    action: action.into(),
                    version: 1,
                    change: Change::Output {
                        key: "file".into(),
                        value: Some(id("path_out")),
                    },
                },
            },
            Command::SetBinding {
                workflow: id("copy_inert"),
                revision: 8,
                node_id: id("copy"),
                binding: match Action::catalog(action, 1, initial.clone()).unwrap() {
                    Action::Catalog(node) => Binding::Catalog(node),
                    _ => unreachable!(),
                },
            },
        ] {
            refuse(&mut draft, command);
        }
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), history);
        draft
            .dispatch(edit(1, 8, "source", Some(Input::Variable(id("source_in")))))
            .unwrap();
        let after_source = draft.to_bytes().unwrap();
        let replacement = "  opaque/Đo\u{301}t\tC\n  ";
        draft
            .dispatch(edit(
                1,
                9,
                "destination",
                Some(Input::FilePath(replacement.into())),
            ))
            .unwrap();
        let after = draft.to_bytes().unwrap();
        let saved: Value = serde_json::from_slice(&after).unwrap();
        assert_eq!(
            saved["body"][0]["inputs"]["source"],
            json!({"kind":"variable","id":"source_in"})
        );
        assert_eq!(
            saved["body"][0]["inputs"]["destination"]["value"]["value"],
            replacement
        );
        assert_eq!(
            saved["body"][0]["inputs"]["collision"]["value"]["value"],
            "fail"
        );
        assert_eq!(saved["body"][0]["outputs"]["file"], "path_local");
        assert_eq!(draft.editor().undo_depth(), 3);
        let mut reopened = open(&after);
        reopened
            .dispatch(edit(
                1,
                10,
                "destination",
                Some(Input::FilePath(replacement.into())),
            ))
            .unwrap();
        assert_eq!(reopened.to_bytes().unwrap(), after);
        assert_eq!(reopened.editor().undo_depth(), 0);
        draft.dispatch(Command::Undo).unwrap();
        let mut expected: Value = serde_json::from_slice(&after_source).unwrap();
        expected["revision"] = json!(11);
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            expected
        );
        assert_eq!(draft.editor().undo_depth(), 2);
    }
}

#[test]
fn saved_transfer_paths_refuse_full_workflow_wire_before_publish() {
    for action in [COPY, "file.move"] {
        let mut draft = seed();
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: id("copy_inert"),
                    revision: 7,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: id("copy"),
                action: Action::catalog(
                    action,
                    1,
                    shape(
                        Input::FilePath(SOURCE.into()),
                        Input::FilePath(DESTINATION.into()),
                        "path_local",
                    ),
                )
                .unwrap(),
            })
            .unwrap();
        let mut value: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        let width = serde_json::to_vec(&value).unwrap().len();
        let name_len = value["name"].as_str().unwrap().len();
        value["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - width + name_len));
        let mut full = open(&serde_json::to_vec(&value).unwrap());
        assert_eq!(full.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
        for key in ["source", "destination"] {
            assert_eq!(
                refuse(
                    &mut full,
                    Command::SetBinding {
                        workflow: id("copy_inert"),
                        revision: 8,
                        node_id: id("copy"),
                        binding: Binding::Field {
                            action: action.into(),
                            version: 1,
                            change: Change::Input {
                                key: key.into(),
                                value: Some(Input::FilePath("x".repeat(1024)))
                            }
                        },
                    }
                ),
                DraftEditError::WireTooLarge
            );
        }
    }
}
