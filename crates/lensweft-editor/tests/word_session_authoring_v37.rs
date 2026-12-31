//! Synthetic inert workflow authoring only. No document/file/Office effects.
use lensweft_editor::workflow::{
    decode,
    word_session::{self, CLOSE_ID, EXPORT_PDF_ID, FILL_ID, OPEN_ID, SAVE_ID},
    word_session_lifecycle::{
        validate_word_sessions, word_sessions_before, word_sessions_for_saved_close,
    },
    OpenedWorkflow, WorkflowDraft,
};
use lensweft_editor::{
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn id(v: &str) -> Id {
    Id::new(v).unwrap()
}
fn var(v: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(v),
        name: v.into(),
        ty,
        scope,
    }
}
fn base() -> WorkflowDraft {
    let declarations = vec![
        var("word_one", Scalar::WordSession, Scope::Local),
        var("word_two", Scalar::WordSession, Scope::Local),
        var("excel", Scalar::ExcelSession, Scope::Local),
        var("template", Scalar::FilePath, Scope::Input),
        var("path_out", Scalar::FilePath, Scope::Output),
        var("wrong_scope", Scalar::FilePath, Scope::Local),
        var("mapping", Scalar::Record, Scope::Input),
        var("second_mapping", Scalar::Record, Scope::Input),
        var("local_record", Scalar::Record, Scope::Local),
    ];
    WorkflowDraft::new(
        "Symbolic Word",
        EditorSession::new(
            WorkflowDocument::with_variables(id("inert_word"), 0, vec![], declarations).unwrap(),
        ),
    )
}
fn action(
    id_: &str,
    inputs: impl IntoIterator<Item = (&'static str, Input)>,
    outputs: impl IntoIterator<Item = (&'static str, Id)>,
) -> Result<Action, EditError> {
    Action::catalog(
        id_,
        1,
        Bindings {
            inputs: inputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            outputs: outputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        },
    )
}
fn open(session: &str, path: Input) -> Action {
    action(OPEN_ID, [("path", path)], [("session", id(session))]).unwrap()
}
fn fill(session: &str, mapping: &str) -> Action {
    action(
        FILL_ID,
        [
            ("session", Input::Variable(id(session))),
            ("mapping", Input::Variable(id(mapping))),
        ],
        [],
    )
    .unwrap()
}
fn close(session: &str) -> Action {
    action(
        CLOSE_ID,
        [
            ("session", Input::Variable(id(session))),
            ("save", Input::Boolean(false)),
        ],
        [],
    )
    .unwrap()
}
fn gap(d: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    let doc = d.editor().document();
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}
fn append(d: &mut WorkflowDraft, name: &str, action: Action) -> Result<(), EditError> {
    let left = d.editor().document().body().last().map(|n| n.id().as_str());
    d.dispatch(Command::InsertAction {
        slot: gap(d, left, None),
        node_id: id(name),
        action,
    })
}
fn refused(d: &mut WorkflowDraft, name: &str, action: Action) {
    let before = d.to_bytes().unwrap();
    let depth = d.editor().undo_depth();
    let history = d.editor().history_state();
    assert!(append(d, name, action).is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    assert_eq!(d.editor().undo_depth(), depth);
    assert_eq!(d.editor().history_state(), history);
}
fn wire(d: &WorkflowDraft) -> Value {
    serde_json::from_slice(&d.to_bytes().unwrap()).unwrap()
}
fn rejected_wire(w: Value) {
    let bytes = serde_json::to_vec(&w).unwrap();
    let OpenedWorkflow::ReadOnly(saved) = decode(&bytes).unwrap() else {
        panic!("unsupported wire became editable")
    };
    assert_eq!(saved.original_bytes(), bytes);
}

#[test]
fn word_open_fill_close_have_exact_live_symbolic_custody_and_roundtrip() {
    let mut d = base();
    let choices = word_sessions_before(d.editor().document(), &gap(&d, None, None)).unwrap();
    assert!(choices.live_session_ids().is_empty());
    assert_eq!(
        choices.unbound_session_ids(),
        [id("word_one"), id("word_two")]
    );
    append(
        &mut d,
        "open",
        open("word_one", Input::Variable(id("template"))),
    )
    .unwrap();
    append(&mut d, "fill", fill("word_one", "mapping")).unwrap();
    let summary = validate_word_sessions(d.editor().document()).unwrap();
    assert_eq!(summary.unclosed_session_ids(), [id("word_one")]);
    let bytes = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("exact unclosed draft")
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    append(&mut d, "close", close("word_one")).unwrap();
    assert!(validate_word_sessions(d.editor().document())
        .unwrap()
        .unclosed_session_ids()
        .is_empty());
    let choices =
        word_sessions_before(d.editor().document(), &gap(&d, Some("close"), None)).unwrap();
    assert!(choices.live_session_ids().is_empty());
    assert_eq!(choices.unbound_session_ids(), [id("word_two")]);
    let before_close = gap(&d, Some("fill"), Some("close"));
    assert_eq!(
        word_sessions_for_saved_close(d.editor().document(), &before_close, &id("close")).unwrap(),
        [id("word_one")]
    );
    refused(&mut d, "after", fill("word_one", "mapping"));
    refused(&mut d, "duplicate_close", close("word_one"));
    refused(
        &mut d,
        "reopen_same",
        open("word_one", Input::Variable(id("template"))),
    );
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(
        validate_word_sessions(d.editor().document())
            .unwrap()
            .unclosed_session_ids(),
        [id("word_one")]
    );
}
#[test]
fn exact_modes_and_scopes_refuse_forward_wrong_type_and_alias_without_mutation() {
    let mut d = base();
    refused(&mut d, "forward", fill("word_one", "mapping"));
    refused(
        &mut d,
        "excel_open",
        open("excel", Input::Variable(id("template"))),
    );
    append(
        &mut d,
        "real",
        open("word_one", Input::Variable(id("template"))),
    )
    .unwrap();
    refused(&mut d, "local_record", fill("word_one", "local_record"));
    refused(
        &mut d,
        "wrong_path",
        open("word_two", Input::Variable(id("wrong_scope"))),
    );
    assert!(action(
        CLOSE_ID,
        [
            ("session", Input::Variable(id("word_one"))),
            ("save", Input::Boolean(true))
        ],
        []
    )
    .is_err());
    assert!(action(
        SAVE_ID,
        [
            ("session", Input::Variable(id("word_one"))),
            ("path", Input::Variable(id("path_out"))),
            ("collision", Input::Text("fail".into()))
        ],
        [("file", id("path_out"))]
    )
    .is_err());
    assert!(action(
        EXPORT_PDF_ID,
        [
            ("session", Input::Variable(id("word_one"))),
            ("path", Input::FilePath("x".into())),
            ("collision", Input::Text("overwrite".into()))
        ],
        [("file", id("path_out"))]
    )
    .is_err());
    // Both unavailable signed v1 profiles stay refused, even with the donor's fail token.
    for id in [SAVE_ID, EXPORT_PDF_ID] {
        assert!(word_session::fields(id, 1).is_none());
        assert!(action(
            id,
            [
                ("session", Input::Variable(self::id("word_one"))),
                ("path", Input::FilePath("opaque".into())),
                ("collision", Input::Text("fail".into())),
            ],
            [("file", self::id("path_out"))],
        )
        .is_err());
    }
    let fields = word_session::fields(OPEN_ID, 1).unwrap();
    assert!(var("v", Scalar::WordSession, Scope::Local)
        .validate_reference(&fields[1])
        .is_ok());
    assert!(var("v", Scalar::WordSession, Scope::Input)
        .validate_reference(&fields[1])
        .is_err());
    assert!(var("v", Scalar::ExcelSession, Scope::Local)
        .validate_reference(&fields[1])
        .is_err());
}
#[test]
fn saved_edit_rechecks_exact_shape_scope_and_whole_sequence() {
    let mut d = base();
    append(
        &mut d,
        "open",
        open("word_one", Input::Variable(id("template"))),
    )
    .unwrap();
    append(&mut d, "fill", fill("word_one", "mapping")).unwrap();
    let before = wire(&d);
    let doc = d.editor().document();
    let cmd = Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: id("open"),
        binding: Binding::Field {
            action: OPEN_ID.into(),
            version: 1,
            change: Change::Input {
                key: "path".into(),
                value: Some(Input::FilePath("  literal template  ".into())),
            },
        },
    };
    d.dispatch(cmd).unwrap();
    let after = wire(&d);
    assert_eq!(after["body"][1], before["body"][1]);
    assert_eq!(
        after["body"][0]["inputs"]["path"]["value"]["value"],
        "  literal template  "
    );
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&d)["body"], before["body"]);
    let doc = d.editor().document();
    let changed = Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: id("fill"),
        binding: Binding::Field {
            action: FILL_ID.into(),
            version: 1,
            change: Change::Input {
                key: "session".into(),
                value: Some(Input::Variable(id("word_two"))),
            },
        },
    };
    let bytes = d.to_bytes().unwrap();
    let depth = d.editor().undo_depth();
    assert!(d.dispatch(changed).is_err());
    assert_eq!(d.to_bytes().unwrap(), bytes);
    assert_eq!(d.editor().undo_depth(), depth);
    let mut bad = before.clone();
    bad["body"][1]["inputs"]["mapping"] =
        json!({"kind":"literal","value":{"type":"Record","value":{}}});
    rejected_wire(bad);
    let mut foreign = before;
    foreign["variables"][0]["scope"] = json!("input");
    rejected_wire(foreign);
}

#[test]
fn atomic_new_local_and_stale_cross_workflow_gaps_are_refused() {
    let mut d = base();
    let slot = gap(&d, None, None);
    d.dispatch(Command::InsertActionWithLocals {
        slot: slot.clone(),
        node_id: id("new_open"),
        action: open("new_word", Input::FilePath("opaque".into())),
        variables: vec![var("new_word", Scalar::WordSession, Scope::Local)],
    })
    .unwrap();
    assert_eq!(d.editor().undo_depth(), 1);
    assert!(word_sessions_before(d.editor().document(), &slot).is_err());
    let mut foreign = gap(&d, Some("new_open"), None);
    foreign.workflow = id("foreign");
    assert!(word_sessions_before(d.editor().document(), &foreign).is_err());
    d.dispatch(Command::Undo).unwrap();
    assert!(!d
        .editor()
        .document()
        .variables()
        .iter()
        .any(|v| v.id == id("new_word")));
    assert!(d.editor().document().body().is_empty());
}

#[test]
fn whole_binding_move_and_delete_preserve_live_order_and_single_undo() {
    let mut d = base();
    append(
        &mut d,
        "open",
        open("word_one", Input::Variable(id("template"))),
    )
    .unwrap();
    append(&mut d, "fill", fill("word_one", "mapping")).unwrap();
    append(&mut d, "close", close("word_one")).unwrap();
    let before = d.to_bytes().unwrap();
    let depth = d.editor().undo_depth();
    let doc = d.editor().document();
    let delete = Command::DeleteAction {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        node_id: id("open"),
    };
    assert!(d.dispatch(delete).is_err());
    let after = gap(&d, Some("close"), None);
    assert!(d
        .dispatch(Command::MoveAction {
            slot: after,
            node_id: id("open")
        })
        .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    assert_eq!(d.editor().undo_depth(), depth);
    let Action::Catalog(node) = fill("word_one", "second_mapping") else {
        panic!("catalog")
    };
    let doc = d.editor().document();
    d.dispatch(Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: id("fill"),
        binding: Binding::Catalog(node),
    })
    .unwrap();
    assert_eq!(d.editor().undo_depth(), depth + 1);
    d.dispatch(Command::Undo).unwrap();
    let mut prior: Value = serde_json::from_slice(&before).unwrap();
    let actual = wire(&d);
    prior["revision"] = actual["revision"].clone();
    assert_eq!(prior, actual);
}

#[test]
fn word_native_open_exact_c3_seed_accepts_synthetic_path_unicode_atomic_local() {
    let seed = json!({"schema_version":1,"workflow_id":"inert_word_native","name":"Inert Word","revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
        "variables":[{"id":"mapping","name":"Mapping","scope":"input","type":"Record"},
        {"id":"not_mapping","name":"Local Record","scope":"local","type":"Record"},
        {"id":"file","name":"Path result","scope":"output","type":"FilePath"},
        {"id":"excel","name":"Existing Excel session","scope":"local","type":"ExcelSession"}]});
    let OpenedWorkflow::Editable(mut d) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("exact seed")
    };
    let action = open("var_7", Input::FilePath("  opaque template.docx  ".into()));
    let variable = Variable {
        id: id("var_7"),
        name: "Phiên Word".into(),
        ty: Scalar::WordSession,
        scope: Scope::Local,
    };
    let slot = gap(&d, None, None);
    d.dispatch_with_diagnostic(Command::InsertActionWithLocals {
        slot,
        node_id: id("read_7"),
        action,
        variables: vec![variable],
    })
    .unwrap();
    assert_eq!(d.editor().undo_depth(), 1);
    assert_eq!(
        validate_word_sessions(d.editor().document())
            .unwrap()
            .unclosed_session_ids(),
        [id("var_7")]
    );
    assert_eq!(
        wire(&d)["body"][0]["inputs"]["path"]["value"]["value"],
        "  opaque template.docx  "
    );
}
