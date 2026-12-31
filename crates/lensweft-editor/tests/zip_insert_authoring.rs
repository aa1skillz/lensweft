//! Synthetic ZIP workflow authoring. Tests never create, read, or open archives.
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

const ZIP: &str = "file.zip";
const REV: u64 = 7;
const TARGET: &str = "synthetic target";
const FILES: [&str; 3] = ["  synthetic target  ", "a e\u{301}\n", "a é"];

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn variable(raw: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(raw),
        name: "Same".into(),
        ty,
        scope,
    }
}

fn empty() -> WorkflowDraft {
    WorkflowDraft::new(
        "Inert ZIP configuration",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("inert_zip"),
                REV,
                vec![],
                vec![
                    variable("input", Scalar::FilePath, Scope::Input),
                    variable("local_file", Scalar::FilePath, Scope::Local),
                    variable("out_file", Scalar::FilePath, Scope::Output),
                    variable("text", Scalar::Text, Scope::Output),
                    variable("list_result", Scalar::List, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    )
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("inert_zip"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("zip"),
        action,
    }
}

fn literal_list() -> Input {
    Input::FilePathList(FilePathList::new(FILES.map(str::to_owned).into()).unwrap())
}

fn bindings(output: &str) -> Bindings {
    Bindings {
        inputs: [
            ("files".into(), literal_list()),
            ("destination".into(), Input::FilePath(TARGET.into())),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(output))].into(),
    }
}

fn configured(output: &str) -> Action {
    Action::catalog(ZIP, 1, bindings(output)).unwrap()
}

fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("supported inert ZIP wire must stay editable");
    };
    draft
}

fn rejected(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let undo = draft.editor().undo_depth();
    let error = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), undo);
    error
}

fn typed_value(paths: &[String]) -> Value {
    json!({
        "type":"List",
        "value": paths.iter().map(|path| json!({"type":"FilePath","value":path}))
            .collect::<Vec<_>>(),
    })
}

#[test]
fn zip_insert_preserves_opaque_typed_path_strings_order_and_one_undo() {
    let mut draft = empty();
    let before = wire(&draft);
    for output in ["local_file", "out_file"] {
        let revision = draft.editor().document().revision();
        draft
            .dispatch(insert(configured(output), revision))
            .unwrap();
        let authored = wire(&draft);
        assert_eq!(authored["schema_version"], 1);
        assert_eq!(authored["variables"], before["variables"]);
        assert_eq!(
            authored["body"],
            json!([{
                "id":"zip", "kind":"action", "action":ZIP, "version":1,
                "inputs":{
                    "files":{"kind":"literal","value":{
                        "type":"List","value":[
                            {"type":"FilePath","value":FILES[0]},
                            {"type":"FilePath","value":FILES[1]},
                            {"type":"FilePath","value":FILES[2]}
                        ]
                    }},
                    "destination":{"kind":"literal","value":{"type":"FilePath","value":TARGET}},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
                },
                "outputs":{"file":output}
            }])
        );
        let bytes = draft.to_bytes().unwrap();
        assert_eq!(editable(&bytes).to_bytes().unwrap(), bytes);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(wire(&draft)["body"], before["body"]);
        assert_eq!(wire(&draft)["variables"], before["variables"]);
    }
    assert_eq!(availability(ZIP, Some(1)), Availability::Unsupported);
}

#[test]
fn zip_insert_refuses_alias_policy_wrong_destination_and_saved_edits() {
    let mut draft = empty();
    for (key, value) in [
        ("files", Input::FilePath("a".into())),
        ("files", Input::Variable(id("list_result"))),
        (
            "files",
            Input::PdfPageList(lensweft_editor::workflow::PdfPageList::new(vec![1]).unwrap()),
        ),
        ("destination", Input::Variable(id("input"))),
        ("destination", Input::Text("not FilePath".into())),
        ("destination", Input::FilePath(FILES[0].into())),
        ("destination", Input::FilePath("    ".into())),
        ("destination", Input::FilePath("é".repeat(512) + "a")),
        ("collision", Input::Text("FAIL".into())),
        ("collision", Input::Text("fail_if_exists".into())),
        ("collision", Input::Text("replace".into())),
        ("collision", Input::Variable(id("text"))),
    ] {
        let mut invalid = bindings("local_file");
        invalid.inputs.insert(key.into(), value);
        assert_eq!(
            Action::catalog(ZIP, 1, invalid),
            Err(EditError::InvalidBinding)
        );
    }
    let mut missing = bindings("local_file");
    missing.inputs.remove("collision");
    assert_eq!(
        Action::catalog(ZIP, 1, missing),
        Err(EditError::InvalidBinding)
    );
    for wrong in ["input", "list_result", "text", "missing"] {
        rejected(&mut draft, insert(configured(wrong), REV));
    }
    rejected(&mut draft, insert(configured("local_file"), REV - 1));
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id("zip"),
            action: configured("inline"),
            variables: vec![Variable {
                name: "New result".into(),
                ..variable("inline", Scalar::FilePath, Scope::Local)
            }],
        },
    );
    draft
        .dispatch(insert(configured("local_file"), REV))
        .unwrap();
    let Action::Catalog(replacement) = configured("out_file") else {
        unreachable!()
    };
    for binding in [
        Binding::Catalog(replacement),
        Binding::Field {
            action: ZIP.into(),
            version: 1,
            change: Change::Output {
                key: "file".into(),
                value: Some(id("out_file")),
            },
        },
    ] {
        rejected(
            &mut draft,
            Command::SetBinding {
                workflow: id("inert_zip"),
                revision: REV + 1,
                node_id: id("zip"),
                binding,
            },
        );
    }
}

#[test]
fn zip_literal_count_and_tagged_byte_limit_are_checked_without_normalization() {
    let numbered = |count| {
        (0..count)
            .map(|i| format!("synthetic {i}"))
            .collect::<Vec<_>>()
    };
    assert!(FilePathList::new(numbered(1)).is_some());
    assert!(FilePathList::new(numbered(128)).is_some());
    assert!(FilePathList::new(numbered(129)).is_none());
    assert!(FilePathList::new(vec!["é".repeat(512)]).is_some());
    assert!(FilePathList::new(vec!["é".repeat(512) + "a"]).is_none());
    assert!(FilePathList::new(vec![]).is_none());
    assert!(FilePathList::new(vec!["   ".into()]).is_none());
    assert!(FilePathList::new(vec!["X".into(), "X".into()]).is_none());
    assert!(FilePathList::new(vec!["X".into(), "x".into(), "X ".into()]).is_some());

    const TYPED_CAP: usize = 65_536;
    let mut paths: Vec<_> = (0..64)
        .map(|i| format!("{i:02}-{}", "X".repeat(980)))
        .collect();
    let measured = serde_json::to_vec(&typed_value(&paths)).unwrap().len();
    let mut padding = TYPED_CAP.checked_sub(measured).unwrap();
    for path in &mut paths {
        let added = padding.min(1024 - path.len());
        path.push_str(&"X".repeat(added));
        padding -= added;
    }
    assert_eq!(padding, 0);
    assert_eq!(
        serde_json::to_vec(&typed_value(&paths)).unwrap().len(),
        TYPED_CAP
    );
    assert!(FilePathList::new(paths.clone()).is_some());
    paths
        .iter_mut()
        .find(|path| path.len() < 1024)
        .unwrap()
        .push('X');
    assert_eq!(
        serde_json::to_vec(&typed_value(&paths)).unwrap().len(),
        TYPED_CAP + 1
    );
    assert!(FilePathList::new(paths).is_none());

    // Escapes count toward the typed compact cap, not only decoded bytes.
    let escaping: Vec<_> = (0..64)
        .map(|i| format!("{i:02}-{}", "\"".repeat(600)))
        .collect();
    assert!(escaping.iter().all(|path| path.len() <= 1024));
    assert!(serde_json::to_vec(&typed_value(&escaping)).unwrap().len() > TYPED_CAP);
    assert!(FilePathList::new(escaping).is_none());
}

#[test]
fn zip_wire_rejects_other_profiles_and_mistagged_or_duplicate_paths() {
    let mut draft = empty();
    draft
        .dispatch(insert(configured("local_file"), REV))
        .unwrap();
    let stock = wire(&draft);
    let refuses = |edited: &Value| {
        let raw = serde_json::to_vec_pretty(edited).unwrap();
        match decode(&raw) {
            Ok(OpenedWorkflow::ReadOnly(old)) => assert_eq!(old.original_bytes(), raw),
            Err(_) => (),
            Ok(OpenedWorkflow::Editable(_)) => panic!("unadmitted configuration"),
        }
    };
    for payload in [
        json!([]),
        json!(["untagged"]),
        json!([{"type":"Text","value":"typed but not FilePath"}]),
        json!([{"type":"FolderPath","value":"not a file"}]),
        json!([{"type":"FilePath","value":"X","extra":true}]),
        json!([{"type":"FilePath","value":"X"},{"type":"FilePath","value":"X"}]),
    ] {
        let mut invalid = stock.clone();
        invalid["body"][0]["inputs"]["files"]["value"]["value"] = payload;
        refuses(&invalid);
    }
    let mut wrong_version = stock.clone();
    wrong_version["body"][0]["version"] = json!(2);
    refuses(&wrong_version);
    let mut misdirected = stock.clone();
    misdirected["body"][0]["inputs"]["destination"] = stock["body"][0]["inputs"]["files"].clone();
    refuses(&misdirected);
    // A real Merge still must not borrow ZIP's directed destination key.
    let mut merge_with_zip_target = stock.clone();
    merge_with_zip_target["body"][0]["action"] = json!("pdf.merge");
    refuses(&merge_with_zip_target);

    let raw = serde_json::to_string(&stock).unwrap();
    let duplicate = raw.replace(
        r#""type":"FilePath","value":"synthetic target""#,
        r#""type":"FilePath","value":"synthetic target","value":"duplicate""#,
    );
    assert_ne!(duplicate, raw);
    assert!(decode(duplicate.as_bytes()).is_err());
}

#[test]
fn zip_insert_uses_real_workflow_encoder_before_commit_or_history() {
    let mut draft = empty();
    draft.dispatch(insert(configured("out_file"), REV)).unwrap();
    let compact = serde_json::to_vec(&wire(&draft)).unwrap();
    let pad = MAX_WORKFLOW_BYTES - compact.len();
    let padded = |padding: usize| {
        let mut raw = wire(&empty());
        raw["name"] = json!(raw["name"].as_str().unwrap().to_owned() + &"X".repeat(padding));
        editable(&serde_json::to_vec(&raw).unwrap())
    };
    let mut exact = padded(pad);
    exact
        .dispatch_with_diagnostic(insert(configured("out_file"), REV))
        .unwrap();
    let encoded = exact.to_bytes().unwrap();
    assert_eq!(encoded.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(editable(&encoded).to_bytes().unwrap(), encoded);
    assert_eq!(exact.editor().undo_depth(), 1);
    let mut overflow = padded(pad + 1);
    assert_eq!(
        rejected(&mut overflow, insert(configured("out_file"), REV)),
        DraftEditError::WireTooLarge
    );
}
