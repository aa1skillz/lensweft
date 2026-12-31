//! Approved #46 inert authoring only. No archive or filesystem operation.
use lensweft_catalog::{
    availability, resolve, Availability, Choices, Field, FieldType, Kind, Role,
};
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, Id, Input, InsertionSlot, Scalar, Scope, Variable,
};
use serde_json::{json, Value};

mod own_result;

const UNZIP: &str = "file.unzip";
const ARCHIVE: &str = "  synthetic/Đo\u{301}t\tA.zip\n  ";
const TARGET: &str = "  synthetic/đích\tB\n  ";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn wire() -> Value {
    json!({
        "schema_version":1,"workflow_id":"extract_inert","name":"Synthetic",
        "revision":11,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"archive_in","name":"Same","type":"FilePath","scope":"input"},
            {"id":"folder_in","name":"Same","type":"FolderPath","scope":"input"},
            {"id":"folder_local","name":"Same","type":"FolderPath","scope":"local"},
            {"id":"archive_local","name":"Same","type":"FilePath","scope":"local"},
            {"id":"files_local","name":"Same","type":"List","scope":"local"},
            {"id":"files_out","name":"Same","type":"List","scope":"output"},
            {"id":"text_out","name":"Same","type":"Text","scope":"output"}
        ],
        "body":[]
    })
}

fn open(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("typed inert Extract archive must reopen as an editable design");
    };
    draft
}

fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("extract_inert"),
        revision: 11,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn bindings(source: Input, destination: Input, files: &str) -> Bindings {
    Bindings {
        inputs: [
            ("source".into(), source),
            ("destination".into(), destination),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("files".into(), id(files))].into(),
    }
}

fn literal(result: &str) -> Bindings {
    bindings(
        Input::FilePath(ARCHIVE.into()),
        Input::FolderPath(TARGET.into()),
        result,
    )
}

fn exact(b: Bindings) -> Action {
    Action::catalog(UNZIP, 1, b).expect("exact previously approved inert file.unzip v1")
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: slot(),
        node_id: id("archive_step"),
        action,
    }
}

fn refuse(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let state = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    let error = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), state);
    assert_eq!(draft.editor().undo_depth(), depth);
    error
}

#[test]
fn unzip_v1_exact_opaque_source_folder_and_writable_list_round_trip() {
    assert_eq!(availability(UNZIP, Some(1)), Availability::Unsupported);
    for (source, source_wire) in [
        (
            Input::FilePath(ARCHIVE.into()),
            json!({"kind":"literal","value":{"type":"FilePath","value":ARCHIVE}}),
        ),
        (
            Input::Variable(id("archive_in")),
            json!({"kind":"variable","id":"archive_in"}),
        ),
    ] {
        for (destination, destination_wire) in [
            (
                Input::FolderPath(TARGET.into()),
                json!({"kind":"literal","value":{"type":"FolderPath","value":TARGET}}),
            ),
            (
                Input::Variable(id("folder_in")),
                json!({"kind":"variable","id":"folder_in"}),
            ),
        ] {
            for result in ["files_local", "files_out"] {
                let original = wire();
                let mut draft = open(&serde_json::to_vec(&original).unwrap());
                draft
                    .dispatch_with_diagnostic(insert(exact(bindings(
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
                        "id":"archive_step","kind":"action","action":UNZIP,"version":1,
                        "inputs":{"source":source_wire,"destination":destination_wire,
                            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}},
                        "outputs":{"files":result}
                    })
                );
                assert_eq!(saved["variables"], original["variables"]);
                assert_eq!(saved["resources"], original["resources"]);
                assert_eq!(open(&bytes).to_bytes().unwrap(), bytes);
                assert_eq!(draft.editor().undo_depth(), 1);
                refuse(
                    &mut draft,
                    Command::SetBinding {
                        workflow: id("extract_inert"),
                        revision: 12,
                        node_id: id("archive_step"),
                        binding: Binding::Field {
                            action: UNZIP.into(),
                            version: 1,
                            change: Change::Output {
                                key: "files".into(),
                                value: Some(id(if result == "files_local" {
                                    "files_out"
                                } else {
                                    "files_local"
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
fn unzip_v1_refuses_other_policies_modes_types_and_undeclared_outputs() {
    let base = literal("files_out");
    let _ = exact(base.clone());
    for (key, wrong) in [
        ("source", Some(Input::FolderPath(ARCHIVE.into()))),
        ("destination", Some(Input::FilePath(TARGET.into()))),
        ("destination", Some(Input::FolderPath(" \t\n ".into()))),
        ("destination", Some(Input::Variable(id("files_out")))),
        ("collision", None),
        ("collision", Some(Input::Text("FAIL".into()))),
        ("collision", Some(Input::Text("skip".into()))),
        ("collision", Some(Input::Text("replace".into()))),
        ("collision", Some(Input::Variable(id("archive_in")))),
    ] {
        let mut b = base.clone();
        b.inputs.remove(key);
        if let Some(value) = wrong {
            b.inputs.insert(key.into(), value);
        }
        assert!(Action::catalog(UNZIP, 1, b).is_err(), "{key}");
    }
    assert!(Action::catalog(UNZIP, 2, base.clone()).is_err());
    assert!(Action::catalog("file.delete", 1, base).is_err());
    let mut draft = open(&serde_json::to_vec(&wire()).unwrap());
    for id in [
        "archive_in",
        "archive_local",
        "folder_local",
        "text_out",
        "missing",
    ] {
        refuse(&mut draft, insert(exact(literal(id))));
    }
    for (key, wrong) in [
        ("source", "folder_in"),
        ("source", "archive_local"),
        ("destination", "archive_in"),
        ("destination", "folder_local"),
        ("destination", "missing"),
    ] {
        let mut binding = literal("files_out");
        binding
            .inputs
            .insert(key.into(), Input::Variable(id(wrong)));
        refuse(&mut draft, insert(exact(binding)));
    }
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(),
            node_id: id("archive_step"),
            action: exact(literal("future")),
            variables: vec![Variable {
                id: id("future"),
                name: "Future".into(),
                ty: Scalar::List,
                scope: Scope::Local,
            }],
        },
    );
}

#[test]
fn unzip_v1_folder_reference_is_the_exact_signed_input_only() {
    let _ = exact(literal("files_out"));
    let resolve_input = |action, key| {
        let Kind::Action(value) = &resolve(action, Some(1)).unwrap().kind else {
            panic!("canonical action");
        };
        value
            .fields
            .iter()
            .find(|field| field.key == key && field.ty == FieldType::FolderPath)
            .unwrap()
    };
    let destination = resolve_input(UNZIP, "destination");
    assert_eq!(destination.role, Role::Input);
    let folder = Variable {
        id: id("folder_in"),
        name: "Same".into(),
        ty: Scalar::FolderPath,
        scope: Scope::Input,
    };
    assert!(folder.validate_reference(destination).is_ok());
    let lookalike = Field {
        key: "destination",
        role: Role::Input,
        ty: FieldType::FolderPath,
        required: true,
        choices: Choices::Unspecified,
    };
    assert!(folder.validate_reference(&lookalike).is_err());
    assert!(folder
        .validate_reference(resolve_input("pdf.split", "folder"))
        .is_err());
    let chooser = resolve_input("system.choose_folder", "folder");
    assert_eq!(chooser.role, Role::Output);
    assert!(folder.validate_reference(chooser).is_err());
    let output = Variable {
        scope: Scope::Output,
        ..folder
    };
    assert!(output.validate_reference(chooser).is_ok());
    let detached = Field {
        key: "folder",
        role: Role::Output,
        ty: FieldType::FolderPath,
        required: true,
        choices: Choices::Unspecified,
    };
    assert!(output.validate_reference(&detached).is_err());
}

#[test]
fn unzip_v1_unpersistable_insert_never_adds_history_or_revision() {
    let action = exact(literal("files_out"));
    let mut payload = wire();
    let size = serde_json::to_vec(&payload).unwrap().len();
    payload["name"] = "x"
        .repeat(MAX_WORKFLOW_BYTES - size + "Synthetic".len())
        .into();
    let bytes = serde_json::to_vec(&payload).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let mut draft = open(&bytes);
    assert_eq!(
        refuse(&mut draft, insert(action)),
        DraftEditError::WireTooLarge
    );
}
