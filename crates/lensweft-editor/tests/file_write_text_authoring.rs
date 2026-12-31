//! Inert File Write Text v1 authoring; a path is workflow data, never a file handle.
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument, FILE_WRITE_TEXT_ID,
};
use serde_json::{json, Value};

mod own_result;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn var(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: "Synthetic".into(),
        ty,
        scope,
    }
}

fn editor() -> EditorSession {
    EditorSession::new(
        WorkflowDocument::with_variables(
            id("write_workflow"),
            7,
            vec![],
            vec![
                var("path_in", Scalar::FilePath, Scope::Input),
                var("text_in", Scalar::Text, Scope::Input),
                var("out_local", Scalar::FilePath, Scope::Local),
                var("out_workflow", Scalar::FilePath, Scope::Output),
                var("wrong_output", Scalar::Text, Scope::Output),
            ],
        )
        .unwrap(),
    )
}

fn slots(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("write_workflow"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn inputs() -> Bindings {
    Bindings {
        inputs: [
            ("path".into(), Input::Variable(id("path_in"))),
            ("text".into(), Input::Variable(id("text_in"))),
            ("collision".into(), Input::Text("fail_if_exists".into())),
        ]
        .into(),
        outputs: [("file".into(), id("out_local"))].into(),
    }
}

fn author(bindings: Bindings) -> Result<Action, EditError> {
    Action::catalog(FILE_WRITE_TEXT_ID, 1, bindings)
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: slots(7),
        node_id: id("write"),
        action,
    }
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("the inert authored workflow must reopen");
    };
    draft
}

#[test]
fn file_write_text_preserves_distinct_path_text_and_encoding_in_existing_destinations() {
    let path = "  opaque/Đo\u{301}t\tA\n  ";
    let text = "  Nội dung\r\n\t ";
    for use_literal in [false, true] {
        let mut bindings = inputs();
        let (target, path_wire, text_wire) = if use_literal {
            bindings
                .inputs
                .insert("path".into(), Input::FilePath(path.into()));
            bindings
                .inputs
                .insert("text".into(), Input::Text(text.into()));
            bindings
                .inputs
                .insert("encoding".into(), Input::Text("utf-8".into()));
            (
                "out_workflow",
                json!({"kind":"literal","value":{"type":"FilePath","value":path}}),
                json!({"kind":"literal","value":{"type":"Text","value":text}}),
            )
        } else {
            (
                "out_local",
                json!({"kind":"variable","id":"path_in"}),
                json!({"kind":"variable","id":"text_in"}),
            )
        };
        bindings.outputs.insert("file".into(), id(target));
        let mut draft = WorkflowDraft::new("Synthetic", editor());
        let before = draft.editor().document().variables().to_vec();
        let history = draft.editor().history_state();
        draft.dispatch(insert(author(bindings).unwrap())).unwrap();
        let saved = draft.to_bytes().unwrap();
        let wire: Value = serde_json::from_slice(&saved).unwrap();
        let node = &wire["body"][0];
        assert_eq!(node["inputs"]["path"], path_wire);
        assert_eq!(node["inputs"]["text"], text_wire);
        assert_eq!(
            node["inputs"]["collision"],
            json!({"kind":"literal","value":{"type":"Text","value":"fail_if_exists"}})
        );
        if use_literal {
            assert_eq!(
                node["inputs"]["encoding"],
                json!({"kind":"literal","value":{"type":"Text","value":"utf-8"}})
            );
        } else {
            assert!(node["inputs"].get("encoding").is_none());
        }
        assert_eq!(node["outputs"], json!({"file":target}));
        assert_eq!(draft.editor().document().variables(), before);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(reopen(&saved).to_bytes().unwrap(), saved);
        draft.dispatch(Command::Undo).unwrap();
        assert!(draft.editor().document().body().is_empty());
        assert_eq!(draft.editor().document().variables(), before);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }

    let mut empty = inputs();
    empty
        .inputs
        .insert("text".into(), Input::Text(String::new()));
    assert!(
        author(empty).is_ok(),
        "required Text binds even an explicitly empty Text value"
    );
}

#[test]
fn file_write_text_refuses_noncanonical_value_modes_and_source_alias() {
    for (key, value) in [
        ("collision", None),
        ("collision", Some(Input::Text("fail".into()))),
        ("collision", Some(Input::Text("skip".into()))),
        ("collision", Some(Input::Text("replace".into()))),
        ("collision", Some(Input::Variable(id("text_in")))),
        ("encoding", Some(Input::Text(String::new()))),
        ("encoding", Some(Input::Text("UTF-8".into()))),
        ("encoding", Some(Input::Text("utf-16le".into()))),
        ("encoding", Some(Input::Variable(id("text_in")))),
        ("path", Some(Input::FilePath(" \t\n ".into()))),
        ("path", Some(Input::Text("not a FilePath".into()))),
        ("text", None),
        ("text", Some(Input::Boolean(false))),
        ("unexpected", Some(Input::Text("bad".into()))),
    ] {
        let mut bindings = inputs();
        match value {
            Some(value) => {
                bindings.inputs.insert(key.into(), value);
            }
            None => {
                bindings.inputs.remove(key);
            }
        }
        assert_eq!(author(bindings), Err(EditError::InvalidBinding), "{key}");
    }
    let mut alias = inputs();
    alias.outputs.insert("file".into(), id("path_in"));
    assert_eq!(author(alias), Err(EditError::InvalidBinding));
    let mut no_output = inputs();
    no_output.outputs.clear();
    assert_eq!(author(no_output), Err(EditError::InvalidBinding));
}

#[test]
fn file_write_text_refuses_wrong_declaration_types_and_scopes() {
    let mut draft = WorkflowDraft::new("Synthetic", editor());
    let before = draft.to_bytes().unwrap();
    for (key, value, expected) in [
        ("out", "text_in", EditError::InvalidScope),
        ("out", "wrong_output", EditError::InvalidBinding),
        ("path", "out_workflow", EditError::InvalidScope),
        ("path", "text_in", EditError::InvalidBinding),
        ("text", "path_in", EditError::InvalidBinding),
        ("text", "wrong_output", EditError::InvalidScope),
    ] {
        let mut bindings = inputs();
        if key == "out" {
            bindings.outputs.insert("file".into(), id(value));
        } else {
            bindings
                .inputs
                .insert(key.into(), Input::Variable(id(value)));
        }
        assert_eq!(
            draft.dispatch_with_diagnostic(insert(author(bindings).unwrap())),
            Err(DraftEditError::Edit(expected))
        );
        assert_eq!(draft.to_bytes().unwrap(), before);
    }
    let mut bindings = inputs();
    bindings.outputs.insert("file".into(), id("new_out"));
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slots(7),
            node_id: id("write"),
            action: author(bindings).unwrap(),
            variables: vec![Variable {
                name: "New result".into(),
                ..var("new_out", Scalar::FilePath, Scope::Local)
            }],
        },
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);
}

fn padded(mut before: Value, headroom: usize) -> WorkflowDraft {
    before["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
    let width = serde_json::to_vec(&before).unwrap().len();
    before["layout"]["groups"][0]["name"] =
        json!("n".repeat(MAX_WORKFLOW_BYTES - headroom - width));
    reopen(&serde_json::to_vec(&before).unwrap())
}

#[test]
fn file_write_text_workflow_wire_budget_guards_insert_and_saved_set_binding() {
    let mut small = WorkflowDraft::new("Synthetic", editor());
    let ordinary = insert(author(inputs()).unwrap());
    let initial: Value = serde_json::from_slice(&small.to_bytes().unwrap()).unwrap();
    let mut full = padded(initial, 16);
    let original = full.to_bytes().unwrap();
    let history = full.editor().history_state();
    assert_eq!(
        full.dispatch_with_diagnostic(ordinary.clone()),
        Err(DraftEditError::WireTooLarge)
    );
    assert!(full.to_bytes().unwrap() == original);
    assert!(full.editor().document().body().is_empty());
    assert_eq!(full.editor().history_state(), history);
    assert_eq!(full.editor().undo_depth(), 0);

    small.dispatch(ordinary).unwrap();
    let existing: Value = serde_json::from_slice(&small.to_bytes().unwrap()).unwrap();
    let mut saved = padded(existing, 32);
    let before = saved.to_bytes().unwrap();
    let history = saved.editor().history_state();
    assert_eq!(
        saved.dispatch_with_diagnostic(Command::SetBinding {
            workflow: id("write_workflow"),
            revision: 8,
            node_id: id("write"),
            binding: Binding::Field {
                action: FILE_WRITE_TEXT_ID.into(),
                version: 1,
                change: Change::Input {
                    key: "text".into(),
                    value: Some(Input::Text("\"".repeat(100)))
                },
            },
        }),
        Err(DraftEditError::WireTooLarge)
    );
    assert!(saved.to_bytes().unwrap() == before);
    assert_eq!(saved.editor().history_state(), history);
    assert_eq!(saved.editor().undo_depth(), 0);
}

#[test]
fn saved_file_write_text_whole_candidate_is_atomic_and_lossless() {
    let mut draft = WorkflowDraft::new("Synthetic", editor());
    draft.dispatch(insert(author(inputs()).unwrap())).unwrap();
    let before = draft.to_bytes().unwrap();
    let mut proposal = inputs();
    proposal
        .inputs
        .insert("path".into(), Input::FilePath("  Mới / Đ\t\n  ".into()));
    proposal
        .inputs
        .insert("text".into(), Input::Text("  β\r\n  ".into()));
    proposal
        .inputs
        .insert("encoding".into(), Input::Text("utf-8".into()));
    proposal.outputs.insert("file".into(), id("out_workflow"));
    let command = |bindings: Bindings, revision| {
        let Action::Catalog(candidate) = author(bindings).unwrap() else {
            panic!("exact Catalog")
        };
        Command::SetBinding {
            workflow: id("write_workflow"),
            revision,
            node_id: id("write"),
            binding: Binding::Catalog(candidate),
        }
    };
    let history = draft.editor().history_state();
    let mut wrong = proposal.clone();
    wrong.outputs.insert("file".into(), id("wrong_output"));
    assert!(draft.dispatch(command(wrong, 8)).is_err());
    assert!(draft.dispatch(command(proposal.clone(), 7)).is_err());
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    draft.dispatch(command(proposal.clone(), 8)).unwrap();
    let after = draft.to_bytes().unwrap();
    assert_eq!(draft.editor().undo_depth(), 2);
    let wire: Value = serde_json::from_slice(&after).unwrap();
    assert_eq!(
        wire["body"][0]["inputs"]["collision"]["value"]["value"],
        "fail_if_exists"
    );
    assert_eq!(wire["body"][0]["outputs"]["file"], "out_workflow");
    assert_eq!(
        wire["body"][0]["inputs"]["path"]["value"]["value"],
        "  Mới / Đ\t\n  "
    );
    assert_eq!(
        wire["body"][0]["inputs"]["text"]["value"]["value"],
        "  β\r\n  "
    );
    let mut reopened = reopen(&after);
    assert_eq!(reopened.to_bytes().unwrap(), after);
    reopened.dispatch(command(proposal, 9)).unwrap();
    assert_eq!(reopened.to_bytes().unwrap(), after);
    assert_eq!(reopened.editor().undo_depth(), 0);
    draft.dispatch(Command::Undo).unwrap();
    let mut prior: Value = serde_json::from_slice(&before).unwrap();
    prior["revision"] = json!(10);
    let actual: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(actual, prior);
    assert_eq!(draft.editor().undo_depth(), 1);
}
