//! Exact inert File List lower restoration, no folder enumeration or filesystem.
use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, Id, Input, InsertionSlot, Scalar, Scope, Variable,
};
use serde_json::{json, Value};

const FILE_LIST: &str = "file.list";
const FOLDER: &str = "  inert/Đo\u{301}t/0008\t\n ";
const REVISION: u64 = 7;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn editable(wire: &Value) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
    else {
        panic!("the exact existing File List v1 and FolderPath wire must stay editable")
    };
    draft
}

fn wire() -> Value {
    json!({
        "schema_version":1, "workflow_id":"file_list_restore","name":"Synthetic File List",
        "revision":REVISION,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"folder_in","name":"Same","type":"FolderPath","scope":"input"},
            {"id":"folder_local","name":"Same","type":"FolderPath","scope":"local"},
            {"id":"wrong_file","name":"Same","type":"FilePath","scope":"input"},
            {"id":"pattern_in","name":"Same","type":"Text","scope":"input"},
            {"id":"pattern_local","name":"Same","type":"Text","scope":"local"},
            {"id":"list_local","name":"Same","type":"List","scope":"local"},
            {"id":"list_output","name":"Same","type":"List","scope":"output"},
            {"id":"wrong_result","name":"Same","type":"Text","scope":"output"}
        ],
        "body":[]
    })
}

fn attributes(folder: Input, pattern: Option<Input>, output: &str) -> Bindings {
    let mut b = Bindings {
        inputs: [("folder".into(), folder)].into(),
        outputs: [("files".into(), id(output))].into(),
    };
    if let Some(value) = pattern {
        b.inputs.insert("pattern".into(), value);
    }
    b
}

fn action(folder: Input, pattern: Option<Input>, output: &str) -> Action {
    Action::catalog(FILE_LIST, 1, attributes(folder, pattern, output))
        .expect("known inert File List with the signed directed FolderPath/Text/List fields")
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("file_list_restore"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("listing"),
        action,
    }
}

fn reject(draft: &mut WorkflowDraft, attempt: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    let error = draft.dispatch_with_diagnostic(attempt).unwrap_err();
    assert!(draft.to_bytes().unwrap() == before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
    error
}

#[test]
fn file_list_existing_ids_and_optional_pattern_round_trip_with_one_undo() {
    let _ = action(Input::FolderPath(FOLDER.into()), None, "list_local");
    assert_eq!(availability(FILE_LIST, Some(1)), Availability::Unsupported);
    for (folder, exact_folder, output) in [
        (
            Input::FolderPath(FOLDER.into()),
            json!({"kind":"literal","value":{"type":"FolderPath","value":FOLDER}}),
            "list_local",
        ),
        (
            Input::Variable(id("folder_in")),
            json!({"kind":"variable","id":"folder_in"}),
            "list_output",
        ),
    ] {
        for (pattern, exact_pattern) in [
            (None, None),
            (
                Some(Input::Text(String::new())),
                Some(json!({"kind":"literal","value":{"type":"Text","value":""}})),
            ),
            (
                Some(Input::Text("  *.txt  ".into())),
                Some(json!({"kind":"literal","value":{"type":"Text","value":"  *.txt  "}})),
            ),
            (
                Some(Input::Variable(id("pattern_in"))),
                Some(json!({"kind":"variable","id":"pattern_in"})),
            ),
        ] {
            let base = wire();
            let mut draft = editable(&base);
            draft
                .dispatch_with_diagnostic(insert(action(folder.clone(), pattern, output), REVISION))
                .unwrap();
            let bytes = draft.to_bytes().unwrap();
            let expected: Value = serde_json::from_slice(&bytes).unwrap();
            let mut exact_inputs = json!({"folder":exact_folder});
            if let Some(value) = exact_pattern {
                exact_inputs["pattern"] = value;
            }
            assert_eq!(
                expected["body"][0],
                json!({
                    "kind":"action","id":"listing","action":FILE_LIST,"version":1,
                    "inputs":exact_inputs,"outputs":{"files":output}
                })
            );
            assert_eq!(expected["variables"], base["variables"]);
            assert_eq!(expected["resources"], base["resources"]);
            assert!(editable(&expected).to_bytes().unwrap() == bytes);
            assert_eq!(draft.editor().undo_depth(), 1);
            draft.dispatch(Command::Undo).unwrap();
            let mut restored: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
            assert_eq!(restored["revision"], json!(REVISION + 2));
            restored["revision"] = json!(REVISION);
            assert_eq!(restored, base);
        }
    }
}

#[test]
fn wrong_wire_scope_and_new_blank_refuse_without_undo_or_local() {
    let right = attributes(Input::FolderPath(FOLDER.into()), None, "list_output");
    assert!(Action::catalog(FILE_LIST, 2, right.clone()).is_err());
    for invalid in [
        attributes(Input::FilePath(FOLDER.into()), None, "list_output"),
        attributes(Input::Text(FOLDER.into()), None, "list_output"),
        attributes(
            Input::FolderPath(FOLDER.into()),
            Some(Input::Boolean(false)),
            "list_output",
        ),
        attributes(Input::Variable(id("list_output")), None, "list_output"),
    ] {
        assert!(Action::catalog(FILE_LIST, 1, invalid).is_err());
    }
    let at_least_one_canonical =
        Action::catalog(FILE_LIST, 1, right).expect("admitted exact FolderPath profile");
    let mut draft = editable(&wire());
    for invalid in [
        action(Input::Variable(id("folder_local")), None, "list_output"),
        action(Input::Variable(id("wrong_file")), None, "list_output"),
        action(
            Input::FolderPath(FOLDER.into()),
            Some(Input::Variable(id("pattern_local"))),
            "list_output",
        ),
        action(Input::FolderPath(FOLDER.into()), None, "wrong_result"),
        action(Input::FolderPath(FOLDER.into()), None, "absent"),
        action(
            Input::FolderPath(" \t\u{2003}\n ".into()),
            None,
            "list_local",
        ),
    ] {
        assert!(matches!(
            reject(&mut draft, insert(invalid, REVISION)),
            DraftEditError::Edit(_)
        ));
    }
    assert!(matches!(
        reject(
            &mut draft,
            Command::InsertActionWithLocal {
                slot: slot(REVISION),
                node_id: id("listing"),
                variable: Variable {
                    id: id("new_list"),
                    name: "New list".into(),
                    ty: Scalar::List,
                    scope: Scope::Local
                },
                action: action(Input::FolderPath(FOLDER.into()), None, "new_list"),
            }
        ),
        DraftEditError::Edit(_)
    ));
    assert!(matches!(
        reject(
            &mut draft,
            insert(at_least_one_canonical.clone(), REVISION + 1)
        ),
        DraftEditError::Edit(_)
    ));
    draft
        .dispatch_with_diagnostic(insert(at_least_one_canonical, REVISION))
        .unwrap();
    assert!(matches!(
        reject(
            &mut draft,
            Command::SetBinding {
                workflow: id("file_list_restore"),
                revision: REVISION + 1,
                node_id: id("listing"),
                binding: Binding::Field {
                    action: FILE_LIST.into(),
                    version: 1,
                    change: Change::Output {
                        key: "files".into(),
                        value: Some(id("list_local"))
                    }
                }
            }
        ),
        DraftEditError::Edit(_)
    ));
}

#[test]
fn file_list_preserves_old_blank_on_load_but_new_wire_overflow_refuses() {
    let configured = action(Input::FolderPath(FOLDER.into()), None, "list_output");
    let mut prior = wire();
    prior["body"] = json!([{"kind":"action","id":"listing","action":FILE_LIST,"version":1,
        "inputs":{"folder":{"kind":"literal","value":{"type":"FolderPath","value":" \t\n "}},"pattern":{"kind":"literal","value":{"type":"Text","value":""}}},
        "outputs":{"files":"list_local"}
    }]);
    let incumbent = editable(&prior);
    let emitted: Value = serde_json::from_slice(&incumbent.to_bytes().unwrap()).unwrap();
    assert_eq!(emitted, prior);
    assert_eq!(incumbent.editor().undo_depth(), 0);

    let mut capped = wire();
    capped["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
    let pad = MAX_WORKFLOW_BYTES - serde_json::to_vec(&capped).unwrap().len();
    capped["layout"]["groups"][0]["name"] = json!("n".repeat(pad));
    assert_eq!(
        serde_json::to_vec(&capped).unwrap().len(),
        MAX_WORKFLOW_BYTES
    );
    assert_eq!(
        reject(&mut editable(&capped), insert(configured, REVISION)),
        DraftEditError::WireTooLarge
    );
}

#[test]
fn existing_v1_folder_path_tag_has_an_editable_file_list_contract() {
    let wire = json!({
        "schema_version":1,"workflow_id":"folder_wire","name":"Inert File List","revision":7,
        "variables":[{"id":"files","name":"Files","type":"List","scope":"local"}],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[{"id":"list","kind":"action","action":"file.list","version":1,
            "inputs":{"folder":{"kind":"literal","value":{"type":"FolderPath","value":"  absent/Đo\u{301}t/0007  "}}},
            "outputs":{"files":"files"}}]
    });
    let draft = editable(&wire);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        wire
    );
}

#[test]
fn saved_file_list_pattern_preserves_unset_empty_reference_and_exact_undo() {
    let mut draft = editable(&wire());
    draft
        .dispatch(insert(
            action(Input::FolderPath(FOLDER.into()), None, "list_output"),
            REVISION,
        ))
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let edit = |version, revision, key: &str, value| Command::SetBinding {
        workflow: id("file_list_restore"),
        revision,
        node_id: id("listing"),
        binding: Binding::Field {
            action: FILE_LIST.into(),
            version,
            change: Change::Input {
                key: key.into(),
                value,
            },
        },
    };
    for invalid in [
        edit(2, 8, "pattern", Some(Input::Text("pattern".into()))),
        edit(1, 7, "pattern", Some(Input::Text("pattern".into()))),
        edit(1, 8, "pattern", Some(Input::Boolean(false))),
        edit(1, 8, "pattern", Some(Input::Variable(id("pattern_local")))),
        edit(1, 8, "pattern", Some(Input::Variable(id("wrong_file")))),
        edit(1, 8, "folder", Some(Input::FilePath("new".into()))),
    ] {
        reject(&mut draft, invalid);
    }
    draft.dispatch(edit(1, 8, "pattern", None)).unwrap();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    draft
        .dispatch(edit(1, 8, "pattern", Some(Input::Text(String::new()))))
        .unwrap();
    let empty = draft.to_bytes().unwrap();
    let empty_wire: Value = serde_json::from_slice(&empty).unwrap();
    assert_eq!(
        empty_wire["body"][0]["inputs"]["pattern"]["value"]["value"],
        ""
    );
    draft
        .dispatch(edit(
            1,
            9,
            "pattern",
            Some(Input::Variable(id("pattern_in"))),
        ))
        .unwrap();
    let saved = draft.to_bytes().unwrap();
    let saved_wire: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(
        saved_wire["body"][0]["inputs"]["pattern"],
        json!({"kind":"variable","id":"pattern_in"})
    );
    assert_eq!(
        saved_wire["body"][0]["inputs"]["folder"]["value"]["value"],
        FOLDER
    );
    assert_eq!(saved_wire["body"][0]["outputs"]["files"], "list_output");
    let mut reopened = editable(&saved_wire);
    assert_eq!(reopened.to_bytes().unwrap(), saved);
    reopened.dispatch(edit(1, 10, "pattern", None)).unwrap();
    let unset: Value = serde_json::from_slice(&reopened.to_bytes().unwrap()).unwrap();
    assert!(unset["body"][0]["inputs"].get("pattern").is_none());
    assert_eq!(reopened.editor().undo_depth(), 1);
    reopened.dispatch(Command::Undo).unwrap();
    let mut expected = saved_wire.clone();
    expected["revision"] = json!(12);
    assert_eq!(
        serde_json::from_slice::<Value>(&reopened.to_bytes().unwrap()).unwrap(),
        expected
    );

    // Legacy blank folder is still decodable and preserved, not newly mutable.
    let mut legacy = saved_wire;
    legacy["body"][0]["inputs"]["folder"]["value"]["value"] = json!("  ");
    let mut legacy = editable(&legacy);
    reject(&mut legacy, edit(1, 10, "pattern", None));
}

#[test]
fn historical_saved_file_list_folder_preserves_pattern_result_and_legacy_blank() {
    let mut draft = editable(&wire());
    draft
        .dispatch(insert(
            action(
                Input::FolderPath(FOLDER.into()),
                Some(Input::Text("  *.txt\t ".into())),
                "list_output",
            ),
            REVISION,
        ))
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let edit = |revision, value| Command::SetBinding {
        workflow: id("file_list_restore"),
        revision,
        node_id: id("listing"),
        binding: Binding::Field {
            action: FILE_LIST.into(),
            version: 1,
            change: Change::Input {
                key: "folder".into(),
                value,
            },
        },
    };
    for invalid in [
        edit(7, Some(Input::Variable(id("folder_in")))),
        edit(8, Some(Input::FolderPath(" \t\n ".into()))),
        edit(8, Some(Input::FilePath("wrong".into()))),
        edit(8, Some(Input::Variable(id("wrong_file")))),
        edit(8, Some(Input::Variable(id("folder_local")))),
        edit(8, None),
    ] {
        reject(&mut draft, invalid);
    }
    assert_eq!(draft.to_bytes().unwrap(), before);
    draft
        .dispatch(edit(8, Some(Input::Variable(id("folder_in")))))
        .unwrap();
    let saved_reference = draft.to_bytes().unwrap();
    let opaque = "  alternative/Đo\u{301}t/0008\tB\n ";
    draft
        .dispatch(edit(9, Some(Input::FolderPath(opaque.into()))))
        .unwrap();
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(
        saved["body"][0]["inputs"]["folder"]["value"]["value"],
        opaque
    );
    assert_eq!(
        saved["body"][0]["inputs"]["pattern"]["value"]["value"],
        "  *.txt\t "
    );
    assert_eq!(saved["body"][0]["outputs"]["files"], "list_output");
    assert_eq!(draft.editor().undo_depth(), 3);
    let bytes = draft.to_bytes().unwrap();
    let mut reopened = editable(&saved);
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    reopened
        .dispatch(edit(10, Some(Input::FolderPath(opaque.into()))))
        .unwrap();
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert_eq!(reopened.editor().undo_depth(), 0);
    draft.dispatch(Command::Undo).unwrap();
    let mut expected: Value = serde_json::from_slice(&saved_reference).unwrap();
    expected["revision"] = json!(11);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        expected
    );
    let mut legacy = saved;
    legacy["body"][0]["inputs"]["folder"]["value"]["value"] = json!(" \t ");
    let mut legacy = editable(&legacy);
    let legacy_bytes = legacy.to_bytes().unwrap();
    legacy
        .dispatch(edit(10, Some(Input::FolderPath(" \t ".into()))))
        .unwrap();
    assert_eq!(legacy.to_bytes().unwrap(), legacy_bytes);
    assert_eq!(legacy.editor().undo_depth(), 0);
    reject(&mut legacy, edit(10, Some(Input::FolderPath(" ".into()))));
    reject(&mut legacy, edit(10, Some(Input::FolderPath("new".into()))));
}

#[test]
fn saved_file_list_folder_and_pattern_full_wire_refusals_are_atomic() {
    let mut draft = editable(&wire());
    draft
        .dispatch(insert(
            action(Input::FolderPath(FOLDER.into()), None, "list_output"),
            REVISION,
        ))
        .unwrap();
    let mut seed: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let width = serde_json::to_vec(&seed).unwrap().len();
    let name_len = seed["name"].as_str().unwrap().len();
    seed["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - width + name_len));
    let mut full = editable(&seed);
    assert_eq!(full.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
    for (key, value) in [
        ("folder", Input::FolderPath("x".repeat(1024))),
        ("pattern", Input::Text("x".repeat(1024))),
    ] {
        assert_eq!(
            reject(
                &mut full,
                Command::SetBinding {
                    workflow: id("file_list_restore"),
                    revision: 8,
                    node_id: id("listing"),
                    binding: Binding::Field {
                        action: FILE_LIST.into(),
                        version: 1,
                        change: Change::Input {
                            key: key.into(),
                            value: Some(value)
                        }
                    },
                }
            ),
            DraftEditError::WireTooLarge
        );
    }
}
