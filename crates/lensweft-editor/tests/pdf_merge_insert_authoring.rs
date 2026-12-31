//! PDF Merge configuration only; all fixtures and bytes stay in memory.
use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, FilePathList, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

mod own_result;

const PDF: &str = "pdf.merge";
const REV: u64 = 7;
const SOURCES: [&str; 2] = ["  Synthetic Đ\r\n  ", "Synthetic e\u{301}"];
const TARGET: &str = "  Synthetic output  ";

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn var(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: "Same caption".into(),
        ty,
        scope,
    }
}

fn empty() -> WorkflowDraft {
    WorkflowDraft::new(
        "Inert Merge PDF",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("inert_merge"),
                REV,
                vec![],
                vec![
                    var("incoming_path", Scalar::FilePath, Scope::Input),
                    var("local_path", Scalar::FilePath, Scope::Local),
                    var("output_path", Scalar::FilePath, Scope::Output),
                    var("wrong_list", Scalar::List, Scope::Local),
                ],
            )
            .unwrap(),
        ),
    )
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("inert_merge"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn paths(sources: &[&str]) -> Input {
    Input::FilePathList(
        FilePathList::new(sources.iter().map(|s| (*s).to_owned()).collect()).unwrap(),
    )
}

fn bindings(output: &str) -> Bindings {
    Bindings {
        inputs: [
            ("files".into(), paths(&SOURCES)),
            ("path".into(), Input::FilePath(TARGET.into())),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(output))].into(),
    }
}

fn configured(output: &str) -> Action {
    Action::catalog(PDF, 1, bindings(output)).unwrap()
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("merge_once"),
        action,
    }
}

fn value(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn editable(raw: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(raw).unwrap() else {
        panic!("exact typed Merge configuration should reopen as editable");
    };
    draft
}

fn refuse(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = (
        draft.to_bytes().unwrap(),
        draft.editor().history_state(),
        draft.editor().undo_depth(),
    );
    let error = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert_eq!(
        before,
        (
            draft.to_bytes().unwrap(),
            draft.editor().history_state(),
            draft.editor().undo_depth(),
        )
    );
    error
}

#[test]
fn pdf_merge_inserts_ordered_opaque_paths_with_an_existing_file_result() {
    let mut draft = empty();
    let before = value(&draft);
    for output in ["local_path", "output_path"] {
        let revision = draft.editor().document().revision();
        draft
            .dispatch(insert(configured(output), revision))
            .unwrap();
        let state = value(&draft);
        assert_eq!(state["schema_version"], 1);
        assert_eq!(state["variables"], before["variables"]);
        assert_eq!(
            state["body"],
            json!([{
                "id":"merge_once","kind":"action","action":PDF,"version":1,
                "inputs":{
                    "files":{"kind":"literal","value":{"type":"List","value":[
                        {"type":"FilePath","value":SOURCES[0]},
                        {"type":"FilePath","value":SOURCES[1]}
                    ]}},
                    "path":{"kind":"literal","value":{"type":"FilePath","value":TARGET}},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
                },
                "outputs":{"file":output}
            }])
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        let wire = draft.to_bytes().unwrap();
        assert_eq!(editable(&wire).to_bytes().unwrap(), wire);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(value(&draft)["body"], before["body"]);
    }
    let mut max_members = bindings("output_path");
    max_members.inputs.insert(
        "files".into(),
        Input::FilePathList(
            FilePathList::new((1..=128).map(|n| format!("synthetic {n}")).collect()).unwrap(),
        ),
    );
    assert!(Action::catalog(PDF, 1, max_members).is_ok());
    assert_eq!(availability(PDF, Some(1)), Availability::Unsupported);
}

#[test]
fn pdf_merge_rejects_singletons_wrong_modes_aliases_and_saved_edits() {
    let mut singleton = bindings("output_path");
    singleton
        .inputs
        .insert("files".into(), paths(&SOURCES[..1]));
    assert_eq!(
        Action::catalog(PDF, 1, singleton.clone()),
        Err(EditError::InvalidBinding)
    );
    // ZIP permits a one-member list, but uses a different directed target key.
    let target = singleton.inputs.remove("path").unwrap();
    singleton.inputs.insert("destination".into(), target);
    assert!(Action::catalog("file.zip", 1, singleton).is_ok());
    for (key, input) in [
        ("files", Input::Variable(id("wrong_list"))),
        ("files", Input::FilePath(SOURCES[0].into())),
        ("path", Input::Variable(id("incoming_path"))),
        ("path", Input::FolderPath(TARGET.into())),
        ("path", Input::FilePath(SOURCES[1].into())),
        ("path", Input::FilePath(" \u{00a0}".into())),
        ("path", Input::FilePath("é".repeat(512) + "x")),
        ("collision", Input::Text("skip".into())),
        ("collision", Input::Text("fail_if_exists".into())),
    ] {
        let mut b = bindings("output_path");
        b.inputs.insert(key.into(), input);
        assert_eq!(Action::catalog(PDF, 1, b), Err(EditError::InvalidBinding));
    }
    let mut missing = bindings("output_path");
    missing.inputs.remove("collision");
    assert_eq!(
        Action::catalog(PDF, 1, missing),
        Err(EditError::InvalidBinding)
    );
    let mut draft = empty();
    for wrong in ["incoming_path", "wrong_list", "missing"] {
        refuse(&mut draft, insert(configured(wrong), REV));
    }
    refuse(&mut draft, insert(configured("output_path"), REV - 1));
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id("merge_once"),
            action: configured("fresh_local"),
            variables: vec![Variable {
                name: "New result".into(),
                ..var("fresh_local", Scalar::FilePath, Scope::Local)
            }],
        },
    );
    draft
        .dispatch(insert(configured("output_path"), REV))
        .unwrap();
    let Action::Catalog(replacement) = configured("local_path") else {
        unreachable!()
    };
    for binding in [
        Binding::Catalog(replacement),
        Binding::Field {
            action: PDF.into(),
            version: 1,
            change: Change::Output {
                key: "file".into(),
                value: Some(id("local_path")),
            },
        },
    ] {
        refuse(
            &mut draft,
            Command::SetBinding {
                workflow: id("inert_merge"),
                revision: REV + 1,
                node_id: id("merge_once"),
                binding,
            },
        );
    }
}

#[test]
fn pdf_merge_wire_refuses_foreign_fields_untagged_literals_and_duplicates() {
    let mut draft = empty();
    draft
        .dispatch(insert(configured("output_path"), REV))
        .unwrap();
    let current = value(&draft);
    let refuses = |value: &Value| {
        let raw = serde_json::to_vec(value).unwrap();
        match decode(&raw) {
            Ok(OpenedWorkflow::ReadOnly(retained)) => assert_eq!(retained.original_bytes(), raw),
            Err(_) => (),
            Ok(OpenedWorkflow::Editable(_)) => panic!("unapproved Merge wire was admitted"),
        }
    };
    for files in [
        json!([{"type":"FilePath","value":"only one"}]),
        json!(["plain", "values"]),
        json!([{"type":"Integer","value":"2"},{"type":"Integer","value":"1"}]),
        json!([{"type":"FilePath","value":"same"},{"type":"FilePath","value":"same"}]),
        json!([{"type":"FilePath","value":"file"},{"type":"FolderPath","value":"folder"}]),
    ] {
        let mut bad = current.clone();
        bad["body"][0]["inputs"]["files"]["value"]["value"] = files;
        refuses(&bad);
    }
    for neighbor in ["pdf.split", "pdf.extract_pages", "file.zip"] {
        let mut bad = current.clone();
        bad["body"][0]["action"] = json!(neighbor);
        refuses(&bad);
    }
    let mut bad = current.clone();
    bad["body"][0]["version"] = json!(2);
    refuses(&bad);
    let raw = serde_json::to_string(&current).unwrap();
    let dup = raw.replace(
        r#""type":"FilePath","value":"  Synthetic output  ""#,
        r#""type":"FilePath","value":"  Synthetic output  ","value":"duplicate""#,
    );
    assert_ne!(raw, dup);
    assert!(decode(dup.as_bytes()).is_err());
}

#[test]
fn pdf_merge_insertion_respects_the_existing_wire_preflight_and_undo_boundary() {
    let mut reference = empty();
    reference
        .dispatch(insert(configured("output_path"), REV))
        .unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&value(&reference)).unwrap().len();
    let padded = |padding| {
        let mut wire = value(&empty());
        wire["name"] = json!(wire["name"].as_str().unwrap().to_owned() + &"x".repeat(padding));
        editable(&serde_json::to_vec(&wire).unwrap())
    };
    let mut exact = padded(padding);
    exact
        .dispatch(insert(configured("output_path"), REV))
        .unwrap();
    let bytes = exact.to_bytes().unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(editable(&bytes).to_bytes().unwrap(), bytes);
    assert_eq!(exact.editor().undo_depth(), 1);
    assert_eq!(
        refuse(
            &mut padded(padding + 1),
            insert(configured("output_path"), REV)
        ),
        DraftEditError::WireTooLarge
    );
}
