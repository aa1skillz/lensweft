//! Exact inert PDF Extract authoring; all fixtures and checks are in memory.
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

const PDF: &str = "pdf.extract_pages";
const REV: u64 = 7;
const SOURCE: &str = "  synthetic ე e\u{301} \r\n  ";
const DESTINATION: &str = "  synthetic è  ";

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
        "Inert page configuration",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("inert_extract"),
                REV,
                vec![],
                vec![
                    variable("input", Scalar::FilePath, Scope::Input),
                    variable("local_file", Scalar::FilePath, Scope::Local),
                    variable("out_file", Scalar::FilePath, Scope::Output),
                    variable("text", Scalar::Text, Scope::Output),
                    variable("page_results", Scalar::List, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    )
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("inert_extract"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("extract"),
        action,
    }
}

fn page_list(pages: Vec<u32>) -> Input {
    Input::PdfPageList(PdfPageList::new(pages).unwrap())
}

fn bindings(output: &str) -> Bindings {
    Bindings {
        inputs: [
            ("path".into(), Input::FilePath(SOURCE.into())),
            ("pages".into(), page_list(vec![7, 1_000_000, 2])),
            ("destination".into(), Input::FilePath(DESTINATION.into())),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(output))].into(),
    }
}

fn configured(output: &str) -> Action {
    Action::catalog(PDF, 1, bindings(output)).unwrap()
}

fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("supported inert wire must be editable");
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

#[test]
fn pdf_extract_insert_preserves_exact_typed_literals_order_and_undo() {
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
                "id":"extract", "kind":"action", "action":PDF, "version":1,
                "inputs":{
                    "path":{"kind":"literal","value":{"type":"FilePath","value":SOURCE}},
                    "pages":{"kind":"literal","value":{"type":"List","value":[
                        {"type":"Integer","value":"7"},{"type":"Integer","value":"1000000"},
                        {"type":"Integer","value":"2"}
                    ]}},
                    "destination":{"kind":"literal","value":{"type":"FilePath","value":DESTINATION}},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
                },
                "outputs":{"file":output}
            }])
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        let encoded = draft.to_bytes().unwrap();
        assert_eq!(editable(&encoded).to_bytes().unwrap(), encoded);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(wire(&draft)["body"], before["body"]);
        assert_eq!(wire(&draft)["variables"], before["variables"]);
    }
    assert_eq!(availability(PDF, Some(1)), Availability::Unsupported);
}

#[test]
fn pdf_extract_insert_refuses_paths_aliases_wrong_destinations_and_saved_edits() {
    let mut draft = empty();
    for (key, value) in [
        ("path", Input::Variable(id("input"))),
        ("path", Input::FilePath(DESTINATION.into())),
        ("path", Input::FilePath("   ".into())),
        ("path", Input::FilePath("é".repeat(512) + "x")),
        ("destination", Input::Variable(id("local_file"))),
        ("destination", Input::Text("not FilePath".into())),
        ("destination", Input::FilePath(SOURCE.into())),
        ("collision", Input::Text("FAIL".into())),
        ("collision", Input::Text("fail_if_exists".into())),
        ("collision", Input::Text("replace".into())),
        ("pages", Input::Text("7,2".into())),
        ("pages", Input::Variable(id("page_results"))),
    ] {
        let mut invalid = bindings("local_file");
        invalid.inputs.insert(key.into(), value);
        assert_eq!(
            Action::catalog(PDF, 1, invalid),
            Err(EditError::InvalidBinding)
        );
    }
    let mut missing = bindings("local_file");
    missing.inputs.remove("collision");
    assert_eq!(
        Action::catalog(PDF, 1, missing),
        Err(EditError::InvalidBinding)
    );
    for destination in ["input", "text", "page_results", "missing"] {
        rejected(&mut draft, insert(configured(destination), REV));
    }
    rejected(&mut draft, insert(configured("local_file"), REV - 1));
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id("extract"),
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
            action: PDF.into(),
            version: 1,
            change: Change::Input {
                key: "pages".into(),
                value: Some(page_list(vec![2, 7])),
            },
        },
    ] {
        rejected(
            &mut draft,
            Command::SetBinding {
                workflow: id("inert_extract"),
                revision: REV + 1,
                node_id: id("extract"),
                binding,
            },
        );
    }
}

#[test]
fn pdf_extract_wire_rejects_generic_lists_split_and_noncanonical_pages() {
    assert!(PdfPageList::new((1..=256).collect()).is_some());
    for bad in [
        vec![],
        vec![0],
        vec![1_000_001],
        vec![2, 2],
        (1..=257).collect(),
    ] {
        assert!(PdfPageList::new(bad).is_none());
    }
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
            Ok(OpenedWorkflow::Editable(_)) => panic!("unexpected admitted PDF wire"),
        }
    };
    for value in [
        "0", "01", "1e0", "1.0", "+1", "-1", " 1", "١", "2-7", "1000001",
    ] {
        let mut invalid = stock.clone();
        invalid["body"][0]["inputs"]["pages"]["value"]["value"][0]["value"] = json!(value);
        refuses(&invalid);
    }
    for payload in [
        json!([]),
        json!([{"type":"Integer","value":7}]),
        json!([{"type":"Text","value":"7"}]),
        json!([{"type":"Integer","value":"7","extra":true}]),
        json!([{"type":"Integer","value":"2"},{"type":"Integer","value":"2"}]),
    ] {
        let mut invalid = stock.clone();
        invalid["body"][0]["inputs"]["pages"]["value"]["value"] = payload;
        refuses(&invalid);
    }
    let mut misdirected = stock.clone();
    misdirected["body"][0]["inputs"]["path"] = misdirected["body"][0]["inputs"]["pages"].clone();
    refuses(&misdirected);
    let mut wrong_version = stock.clone();
    wrong_version["body"][0]["version"] = json!(2);
    refuses(&wrong_version);
    // Exact Split v1 now has its own narrow Insert profile; it still cannot
    // treat a FilePath as its FolderPath merely because the text looks valid.
    let split = json!({
        "kind":"action", "id":"extract", "action":"pdf.split", "version":1,
        "inputs":{
            "path":{"kind":"literal","value":{"type":"FilePath","value":SOURCE}},
            "pages":stock["body"][0]["inputs"]["pages"],
            "folder":{"kind":"literal","value":{"type":"FilePath","value":"synthetic folder"}},
            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        },
        "outputs":{"files":"page_results"}
    });
    let mut not_admitted = stock.clone();
    not_admitted["body"][0] = split;
    refuses(&not_admitted);
    let raw = serde_json::to_string(&stock).unwrap().replace(
        r#""type":"Integer","value":"7""#,
        r#""type":"Integer","value":"7","value":"8""#,
    );
    assert_ne!(raw, serde_json::to_string(&stock).unwrap());
    assert!(decode(raw.as_bytes()).is_err());
}

#[test]
fn pdf_extract_insert_uses_real_wire_limit_before_commit_or_history() {
    let mut draft = empty();
    draft.dispatch(insert(configured("out_file"), REV)).unwrap();
    let compact = serde_json::to_vec(&wire(&draft)).unwrap();
    let padding = MAX_WORKFLOW_BYTES - compact.len();
    let padded = |padding: usize| {
        let mut source = wire(&empty());
        source["name"] = json!(source["name"].as_str().unwrap().to_owned() + &"X".repeat(padding));
        editable(&serde_json::to_vec(&source).unwrap())
    };
    let mut exact = padded(padding);
    exact
        .dispatch_with_diagnostic(insert(configured("out_file"), REV))
        .unwrap();
    let encoded = exact.to_bytes().unwrap();
    assert_eq!(encoded.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(editable(&encoded).to_bytes().unwrap(), encoded);
    assert_eq!(exact.editor().undo_depth(), 1);
    let mut overflow = padded(padding + 1);
    assert_eq!(
        rejected(&mut overflow, insert(configured("out_file"), REV)),
        DraftEditError::WireTooLarge
    );
}
