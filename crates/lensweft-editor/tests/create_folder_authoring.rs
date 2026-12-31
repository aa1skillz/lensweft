//! Previously approved inert Create Folder v1. No operand or filesystem access.
use lensweft_catalog::{availability, resolve, Availability, Kind};
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, Id, Input, InsertionSlot, Scope, Variable,
};
use serde_json::{json, Value};

mod own_result;

const MKDIR: &str = "file.mkdir";
const FOLDER: &str = "  synthetic/Đo\u{301}t\tA\n  ";
const REV: u64 = 7;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn wire() -> Value {
    json!({
        "schema_version":1,"workflow_id":"create_folder_inert","name":"Synthetic",
        "revision":REV,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"folder_in","name":"Same","type":"FolderPath","scope":"input"},
            {"id":"folder_local","name":"Same","type":"FolderPath","scope":"local"},
            {"id":"folder_result","name":"Same","type":"FolderPath","scope":"output"},
            {"id":"file_in","name":"Same","type":"FilePath","scope":"input"},
            {"id":"file_result","name":"Same","type":"FilePath","scope":"output"}
        ],
        "body":[]
    })
}

fn open(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!(
            "the historical typed FolderPath declarations must reopen as an editable inert draft"
        )
    };
    draft
}

fn seed() -> WorkflowDraft {
    open(&serde_json::to_vec(&wire()).unwrap())
}

fn bindings(value: Input, destination: &str) -> Bindings {
    Bindings {
        inputs: [("folder".into(), value)].into(),
        outputs: [("folder".into(), id(destination))].into(),
    }
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("create_folder_inert"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("mkdir"),
        action,
    }
}

fn exact() -> Action {
    Action::catalog(
        MKDIR,
        1,
        bindings(Input::FolderPath(FOLDER.into()), "folder_result"),
    )
    .expect("the signed Create Folder v1 has its previously approved inert typed shape")
}

fn assert_refused(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    let error = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert!(draft.to_bytes().unwrap() == before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
    error
}

#[test]
fn literal_and_reference_round_trip_without_collision_or_runtime() {
    let _ = exact();
    assert_eq!(availability(MKDIR, Some(1)), Availability::Unsupported);
    for (value, expected) in [
        (
            Input::FolderPath(FOLDER.into()),
            json!({"kind":"literal","value":{"type":"FolderPath","value":FOLDER}}),
        ),
        (
            Input::Variable(id("folder_in")),
            json!({"kind":"variable","id":"folder_in"}),
        ),
    ] {
        for destination in ["folder_local", "folder_result"] {
            let mut draft = seed();
            let before: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
            draft
                .dispatch_with_diagnostic(insert(
                    Action::catalog(MKDIR, 1, bindings(value.clone(), destination)).unwrap(),
                    REV,
                ))
                .unwrap();
            let bytes = draft.to_bytes().unwrap();
            let authored: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(
                authored["body"][0],
                json!({
                    "id":"mkdir","kind":"action","action":MKDIR,"version":1,
                    "inputs":{"folder":expected},"outputs":{"folder":destination}
                })
            );
            assert_eq!(authored["resources"], before["resources"]);
            assert_eq!(authored["variables"], before["variables"]);
            assert_eq!(open(&bytes).to_bytes().unwrap(), bytes);
            assert_eq!(draft.editor().undo_depth(), 1);
            for change in [
                Change::Input {
                    key: "folder".into(),
                    value: Some(Input::Variable(id("folder_in"))),
                },
                Change::Output {
                    key: "folder".into(),
                    value: Some(id("folder_result")),
                },
            ] {
                assert!(matches!(
                    assert_refused(
                        &mut draft,
                        Command::SetBinding {
                            workflow: id("create_folder_inert"),
                            revision: REV + 1,
                            node_id: id("mkdir"),
                            binding: Binding::Field {
                                action: MKDIR.into(),
                                version: 1,
                                change
                            },
                        }
                    ),
                    DraftEditError::Edit(_)
                ));
            }
            draft.dispatch(Command::Undo).unwrap();
            let mut after: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
            assert_eq!(after["revision"], json!(REV + 2));
            after["revision"] = json!(REV);
            assert_eq!(after, before);
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }
}

#[test]
fn wrong_direction_type_and_extra_policy_fail_closed() {
    let _ = exact();
    let mut draft = seed();
    for (input, output) in [
        ("folder_in", "folder_in"),
        ("folder_local", "folder_result"),
        ("file_in", "folder_result"),
        ("folder_in", "file_result"),
        ("missing", "folder_result"),
        ("folder_in", "missing"),
    ] {
        let candidate = Action::catalog(MKDIR, 1, bindings(Input::Variable(id(input)), output));
        if input == output {
            assert!(candidate.is_err(), "never alias source and destination");
        } else {
            assert!(matches!(
                assert_refused(&mut draft, insert(candidate.unwrap(), REV)),
                DraftEditError::Edit(_)
            ));
        }
    }
    for input in [
        Input::Text(FOLDER.into()),
        Input::FilePath(FOLDER.into()),
        Input::FolderPath(" \t\n".into()),
    ] {
        assert!(Action::catalog(MKDIR, 1, bindings(input, "folder_result")).is_err());
    }
    let original = bindings(Input::FolderPath(FOLDER.into()), "folder_result");
    assert!(Action::catalog(MKDIR, 2, original.clone()).is_err());
    let mut with_collision = original.clone();
    with_collision
        .inputs
        .insert("collision".into(), Input::Text("fail".into()));
    assert!(Action::catalog(MKDIR, 1, with_collision).is_err());
    let folder_type = draft.editor().document().variables()[0].ty;
    let variable = |scope| Variable {
        id: id("new_folder"),
        name: "New folder".into(),
        ty: folder_type,
        scope,
    };
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id("mkdir"),
            variables: vec![variable(Scope::Local)],
            action: Action::catalog(
                MKDIR,
                1,
                bindings(Input::FolderPath(FOLDER.into()), "new_folder"),
            )
            .unwrap(),
        },
    );
    for command in [
        Command::DeclareWorkflowInput {
            workflow: id("create_folder_inert"),
            revision: REV,
            variable: variable(Scope::Input),
        },
        Command::AddVariable {
            workflow: id("create_folder_inert"),
            revision: REV,
            variable: variable(Scope::Local),
        },
        insert(exact(), REV + 1),
    ] {
        assert!(matches!(
            assert_refused(&mut draft, command),
            DraftEditError::Edit(_)
        ));
    }
    let unrelated = resolve("pdf.split", Some(1)).unwrap();
    let Kind::Action(unrelated) = &unrelated.kind else {
        panic!("signed PDF Split action")
    };
    let held_folder = unrelated
        .fields
        .iter()
        .find(|field| {
            field.key == "folder"
                && field.role == lensweft_catalog::Role::Input
                && field.ty == lensweft_catalog::FieldType::FolderPath
        })
        .unwrap();
    assert!(draft.editor().document().variables()[0]
        .validate_reference(held_folder)
        .is_err());

    draft
        .dispatch_with_diagnostic(insert(exact(), REV))
        .unwrap();
    let mut policy: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    policy["body"][0]["policy"] = json!({"collision":"fail"});
    let malformed = serde_json::to_vec(&policy).unwrap();
    let OpenedWorkflow::ReadOnly(read_only) = decode(&malformed).unwrap() else {
        panic!("a foreign policy must not become editable")
    };
    assert!(read_only.original_bytes() == malformed);
}

#[test]
fn near_capacity_create_folder_insert_refuses_before_mutation() {
    let action = exact();
    let mut raw = wire();
    raw["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&raw).unwrap().len();
    raw["layout"]["groups"][0]["name"] = json!("n".repeat(padding));
    let bytes = serde_json::to_vec(&raw).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let mut draft = open(&bytes);
    assert_eq!(
        assert_refused(&mut draft, insert(action, REV)),
        DraftEditError::WireTooLarge
    );
}
