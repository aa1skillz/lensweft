//! Exact inert PDF Split Insert/codec only. No file, folder or document content is opened.
use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, PdfPageList, WorkflowDraft, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

mod own_result;

const PDF: &str = "pdf.split";
const REV: u64 = 7;
const PATH: &str = "  Synthetic Đ e\u{301}\r\n  ";
const FOLDER: &str = "  Synthetic destination  ";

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
        "Inert Split PDF",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("inert_split"),
                REV,
                vec![],
                vec![
                    var("path_input", Scalar::FilePath, Scope::Input),
                    var("list_local", Scalar::List, Scope::Local),
                    var("list_output", Scalar::List, Scope::Output),
                    var("file_output", Scalar::FilePath, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    )
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("inert_split"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn bindings(output: &str) -> Bindings {
    Bindings {
        inputs: [
            ("path".into(), Input::FilePath(PATH.into())),
            (
                "pages".into(),
                Input::PdfPageList(PdfPageList::new(vec![7, 1_000_000, 2]).unwrap()),
            ),
            ("folder".into(), Input::FolderPath(FOLDER.into())),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("files".into(), id(output))].into(),
    }
}

fn configured(output: &str) -> Action {
    Action::catalog(PDF, 1, bindings(output)).unwrap()
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("split_it"),
        action,
    }
}

fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("exact typed Split configuration should reopen as editable");
    };
    draft
}

fn value(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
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
fn pdf_split_insert_round_trips_exact_typed_inputs_and_existing_list_ids() {
    let mut draft = empty();
    let before = value(&draft);
    for output in ["list_output", "list_local"] {
        let revision = draft.editor().document().revision();
        draft
            .dispatch(insert(configured(output), revision))
            .unwrap();
        let authored = value(&draft);
        assert_eq!(authored["schema_version"], 1);
        assert_eq!(authored["variables"], before["variables"]);
        assert_eq!(
            authored["body"],
            json!([{
                "id":"split_it","kind":"action","action":PDF,"version":1,
                "inputs":{
                    "path":{"kind":"literal","value":{"type":"FilePath","value":PATH}},
                    "pages":{"kind":"literal","value":{"type":"List","value":[
                        {"type":"Integer","value":"7"},{"type":"Integer","value":"1000000"},
                        {"type":"Integer","value":"2"}
                    ]}},
                    "folder":{"kind":"literal","value":{"type":"FolderPath","value":FOLDER}},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
                },
                "outputs":{"files":output}
            }])
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        let bytes = draft.to_bytes().unwrap();
        assert_eq!(editable(&bytes).to_bytes().unwrap(), bytes);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(value(&draft)["body"], before["body"]);
    }
    // The typed folder is not a FilePath alias decision, regardless of bytes.
    let mut same_caption_bytes = bindings("list_output");
    same_caption_bytes
        .inputs
        .insert("folder".into(), Input::FolderPath(PATH.into()));
    assert!(Action::catalog(PDF, 1, same_caption_bytes).is_ok());
    assert_eq!(availability(PDF, Some(1)), Availability::Unsupported);
}

#[test]
fn pdf_split_refuses_wrong_modes_inputs_destinations_and_edits_atomically() {
    let mut draft = empty();
    // A List Workflow Input is not a legal document declaration at all.
    assert!(matches!(
        WorkflowDocument::with_variables(
            id("no_list_input"),
            REV,
            vec![],
            vec![var("list_input", Scalar::List, Scope::Input)],
        ),
        Err(EditError::InvalidScope)
    ));
    for (key, value) in [
        ("path", Input::Variable(id("path_input"))),
        ("path", Input::FolderPath(PATH.into())),
        ("pages", Input::Variable(id("list_local"))),
        ("folder", Input::FilePath(FOLDER.into())),
        ("folder", Input::Variable(id("path_input"))),
        ("folder", Input::FolderPath("\t\u{00a0}".into())),
        ("folder", Input::FolderPath("é".repeat(512) + "x")),
        ("collision", Input::Text("FAIL".into())),
        ("collision", Input::Text("replace".into())),
        ("collision", Input::Text("fail_if_exists".into())),
    ] {
        let mut b = bindings("list_output");
        b.inputs.insert(key.into(), value);
        assert_eq!(Action::catalog(PDF, 1, b), Err(EditError::InvalidBinding));
    }
    let mut missing = bindings("list_output");
    missing.inputs.remove("collision");
    assert_eq!(
        Action::catalog(PDF, 1, missing),
        Err(EditError::InvalidBinding)
    );
    assert!(Action::catalog("pdf.merge", 1, bindings("list_output")).is_err());
    for result in ["path_input", "file_output", "missing"] {
        refuse(&mut draft, insert(configured(result), REV));
    }
    refuse(&mut draft, insert(configured("list_output"), REV - 1));
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id("split_it"),
            action: configured("inline"),
            variables: vec![Variable {
                name: "New result".into(),
                ..var("inline", Scalar::List, Scope::Local)
            }],
        },
    );
    draft
        .dispatch(insert(configured("list_output"), REV))
        .unwrap();
    let Action::Catalog(replacement) = configured("list_local") else {
        unreachable!()
    };
    for binding in [
        Binding::Catalog(replacement),
        Binding::Field {
            action: PDF.into(),
            version: 1,
            change: Change::Output {
                key: "files".into(),
                value: Some(id("list_local")),
            },
        },
    ] {
        refuse(
            &mut draft,
            Command::SetBinding {
                workflow: id("inert_split"),
                revision: REV + 1,
                node_id: id("split_it"),
                binding,
            },
        );
    }
}

#[test]
fn pdf_split_codec_keeps_raw_noncanonical_and_foreign_shapes_outside_editing() {
    let mut draft = empty();
    draft
        .dispatch(insert(configured("list_output"), REV))
        .unwrap();
    let current = value(&draft);
    let refuse_wire = |value: &Value| {
        let raw = serde_json::to_vec(value).unwrap();
        match decode(&raw) {
            Ok(OpenedWorkflow::ReadOnly(old)) => assert_eq!(old.original_bytes(), raw),
            Err(_) => (),
            Ok(OpenedWorkflow::Editable(_)) => panic!("unapproved Split wire opened editable"),
        }
    };
    for (key, bad) in [
        (
            "pages",
            json!({"kind":"literal","value":{"type":"List","value":[{"type":"Integer","value":"01"}]}}),
        ),
        (
            "pages",
            json!({"kind":"literal","value":{"type":"List","value":[{"type":"Integer","value":7}]}}),
        ),
        (
            "pages",
            json!({"kind":"literal","value":{"type":"List","value":[{"type":"Integer","value":"7"},{"type":"Integer","value":"7"}]}}),
        ),
        (
            "folder",
            json!({"kind":"literal","value":{"type":"FilePath","value":FOLDER}}),
        ),
        (
            "collision",
            json!({"kind":"literal","value":{"type":"Text","value":"skip"}}),
        ),
    ] {
        let mut invalid = current.clone();
        invalid["body"][0]["inputs"][key] = bad;
        refuse_wire(&invalid);
    }
    let mut wrong_scope = current.clone();
    wrong_scope["variables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|var| var["id"] == "list_output")
        .unwrap()["scope"] = json!("input");
    refuse_wire(&wrong_scope);
    let mut wrong_version = current.clone();
    wrong_version["body"][0]["version"] = json!(2);
    refuse_wire(&wrong_version);
    let mut renamed_field = current.clone();
    let inputs = renamed_field["body"][0]["inputs"].as_object_mut().unwrap();
    let wrong = inputs.remove("folder").unwrap();
    inputs.insert("destination".into(), wrong);
    refuse_wire(&renamed_field);
    let mut neighbor = current.clone();
    neighbor["body"][0]["action"] = json!("pdf.merge");
    refuse_wire(&neighbor);
    let serialized = serde_json::to_string(&current).unwrap();
    let duplicate = serialized.replace(
        r#""type":"Integer","value":"7""#,
        r#""type":"Integer","value":"7","value":"2""#,
    );
    assert_ne!(serialized, duplicate);
    assert!(decode(duplicate.as_bytes()).is_err());
}

#[test]
fn pdf_split_insert_checks_the_real_canonical_wire_budget_before_history() {
    let mut reference = empty();
    reference
        .dispatch(insert(configured("list_output"), REV))
        .unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&value(&reference)).unwrap().len();
    let padded = |padding| {
        let mut wire = value(&empty());
        wire["name"] = json!(wire["name"].as_str().unwrap().to_owned() + &"x".repeat(padding));
        editable(&serde_json::to_vec(&wire).unwrap())
    };
    let mut exact = padded(padding);
    exact
        .dispatch(insert(configured("list_output"), REV))
        .unwrap();
    let bytes = exact.to_bytes().unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(editable(&bytes).to_bytes().unwrap(), bytes);
    assert_eq!(exact.editor().undo_depth(), 1);
    assert_eq!(
        refuse(
            &mut padded(padding + 1),
            insert(configured("list_output"), REV)
        ),
        DraftEditError::WireTooLarge
    );
}
