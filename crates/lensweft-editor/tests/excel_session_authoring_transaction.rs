use lensweft_editor::{
    workflow::{decode, excel_session_lifecycle::ExcelSessionIssue, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditError, EditorSession, HistoryStateId, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::Value;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn workbook() -> Variable {
    Variable {
        id: id("book"),
        name: "Book".into(),
        ty: Scalar::ExcelSession,
        scope: Scope::Local,
    }
}
fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Excel authoring",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("workflow"),
                1,
                vec![],
                vec![Variable {
                    id: id("rows"),
                    name: "Rows".into(),
                    ty: Scalar::DataTable,
                    scope: Scope::Output,
                }],
            )
            .unwrap(),
        ),
    )
}
fn slot(draft: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    let current = draft.editor().document();
    InsertionSlot {
        workflow: current.id().clone(),
        revision: current.revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}
fn create() -> Action {
    Action::catalog(
        "excel.create",
        1,
        Bindings {
            inputs: Default::default(),
            outputs: [("session".into(), id("book"))].into(),
        },
    )
    .unwrap()
}
fn read() -> Action {
    Action::catalog(
        "excel.read_range",
        1,
        Bindings {
            inputs: [
                ("session".into(), Input::Variable(id("book"))),
                ("sheet".into(), Input::Text("  Tên trang Ω  ".into())),
                ("range".into(), Input::Text("not A1 · opaque".into())),
            ]
            .into(),
            outputs: [("table".into(), id("rows"))].into(),
        },
    )
    .unwrap()
}
fn close() -> Action {
    Action::catalog(
        "excel.close",
        1,
        Bindings {
            inputs: [
                ("session".into(), Input::Variable(id("book"))),
                ("save".into(), Input::Boolean(false)),
            ]
            .into(),
            outputs: Default::default(),
        },
    )
    .unwrap()
}
fn insert(
    draft: &mut WorkflowDraft,
    left: Option<&str>,
    right: Option<&str>,
    name: &str,
    action: Action,
) -> Result<(), EditError> {
    draft.dispatch(Command::InsertAction {
        slot: slot(draft, left, right),
        node_id: id(name),
        action,
    })
}
fn snap(d: &WorkflowDraft) -> (Vec<u8>, HistoryStateId, usize) {
    (
        d.to_bytes().unwrap(),
        d.editor().history_state(),
        d.editor().undo_depth(),
    )
}
fn draft_graph(d: &WorkflowDraft) -> Value {
    let mut value: Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("revision");
    value
}

#[test]
fn excel_session_transitions_and_unclosed_save_open_keep_one_local_identity() {
    let mut d = draft();
    let initial = snap(&d);
    let add = Command::AddVariable {
        workflow: id("workflow"),
        revision: d.editor().document().revision(),
        variable: workbook(),
    };
    assert_eq!(d.dispatch(add), Err(EditError::InvalidScope));
    assert_eq!(snap(&d), initial);
    let create = Command::InsertActionWithLocals {
        slot: slot(&d, None, None),
        node_id: id("create"),
        action: create(),
        variables: vec![workbook()],
    };
    d.dispatch(create).unwrap();
    assert_eq!(d.editor().undo_depth(), 1);
    assert_eq!(
        d.excel_session_summary().unwrap().unclosed_session_ids(),
        &[id("book")]
    );
    insert(&mut d, Some("create"), None, "read", read()).unwrap();
    let before_close = draft_graph(&d);
    let wire = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("unclosed symbolic Excel is editable with a warning")
    };
    assert_eq!(
        reopened
            .excel_session_summary()
            .unwrap()
            .unclosed_session_ids(),
        &[id("book")]
    );
    assert_eq!(
        reopened
            .editor()
            .document()
            .variables()
            .iter()
            .find(|v| v.id == id("book"))
            .unwrap(),
        &workbook()
    );
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(reopened.editor().undo_depth(), 0);

    insert(&mut d, Some("read"), None, "close", close()).unwrap();
    assert!(d
        .excel_session_summary()
        .unwrap()
        .unclosed_session_ids()
        .is_empty());
    let closed = snap(&d);
    assert!(matches!(
        insert(&mut d, Some("close"), None, "after", read()),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::UseAfterClose { .. }
        ))
    ));
    assert!(matches!(
        insert(&mut d, Some("close"), None, "twice", close()),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::DuplicateClose { .. }
        ))
    ));
    assert_eq!(snap(&d), closed);
    let move_close = Command::MoveAction {
        slot: slot(&d, Some("create"), Some("read")),
        node_id: id("close"),
    };
    assert!(matches!(
        d.dispatch(move_close),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::UseAfterClose { .. }
        ))
    ));
    let drop_create = Command::DeleteAction {
        workflow: id("workflow"),
        revision: d.editor().document().revision(),
        scope: vec![],
        node_id: id("create"),
    };
    assert!(matches!(
        d.dispatch(drop_create),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::MissingPriorCreate { .. }
        ))
    ));
    assert_eq!(snap(&d), closed);

    d.dispatch(Command::Undo).unwrap();
    assert_eq!(draft_graph(&d), before_close);
    assert_eq!(
        d.excel_session_summary().unwrap().unclosed_session_ids(),
        &[id("book")]
    );
    d.dispatch(Command::Undo).unwrap();
    d.dispatch(Command::Undo).unwrap();
    assert!(!d
        .editor()
        .document()
        .variables()
        .iter()
        .any(|v| v.id == id("book")));
    assert_eq!(d.editor().undo_depth(), 0);
}

#[test]
fn excel_session_forward_cross_workflow_and_delete_keep_atomic_order() {
    let mut d = draft();
    let init = Command::InsertActionWithLocals {
        slot: slot(&d, None, None),
        node_id: id("create"),
        action: create(),
        variables: vec![workbook()],
    };
    d.dispatch(init).unwrap();
    let only_create = snap(&d);
    let parsed = read();
    assert!(matches!(
        insert(&mut d, None, Some("create"), "forward", parsed.clone()),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::MissingPriorCreate { .. }
        ))
    ));
    let mut alien = slot(&d, Some("create"), None);
    alien.workflow = id("another_workflow");
    assert_eq!(
        d.dispatch(Command::InsertAction {
            slot: alien,
            node_id: id("foreign"),
            action: parsed
        }),
        Err(EditError::WrongWorkflow)
    );
    assert_eq!(snap(&d), only_create);
    let drop = Command::DeleteAction {
        workflow: id("workflow"),
        revision: d.editor().document().revision(),
        scope: vec![],
        node_id: id("create"),
    };
    d.dispatch(drop).unwrap();
    assert!(d
        .excel_session_summary()
        .unwrap()
        .unclosed_session_ids()
        .is_empty());
    assert_eq!(
        d.editor()
            .document()
            .variables()
            .iter()
            .find(|v| v.id == id("book"))
            .unwrap(),
        &workbook()
    );
    let no_producer = snap(&d);
    assert!(matches!(
        insert(&mut d, None, None, "no_producer", read()),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::MissingPriorCreate { .. }
        ))
    ));
    assert_eq!(snap(&d), no_producer);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(
        d.excel_session_summary().unwrap().unclosed_session_ids(),
        &[id("book")]
    );
}

fn open_draft(existing: bool) -> WorkflowDraft {
    let mut vars = vec![
        Variable {
            id: id("path"),
            name: "Opaque path".into(),
            ty: Scalar::FilePath,
            scope: Scope::Input,
        },
        Variable {
            id: id("wrong_path"),
            name: "Wrong scope".into(),
            ty: Scalar::FilePath,
            scope: Scope::Local,
        },
        Variable {
            id: id("sheets"),
            name: "Sheets".into(),
            ty: Scalar::List,
            scope: Scope::Output,
        },
        Variable {
            id: id("wrong_sheets"),
            name: "Wrong type".into(),
            ty: Scalar::Text,
            scope: Scope::Output,
        },
        Variable {
            id: id("input_sheets"),
            name: "Wrong scope list".into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        },
        Variable {
            id: id("rows"),
            name: "Rows".into(),
            ty: Scalar::DataTable,
            scope: Scope::Output,
        },
    ];
    if existing {
        vars.push(workbook());
    }
    WorkflowDraft::new(
        "Symbolic Excel Open",
        EditorSession::new(
            WorkflowDocument::with_variables(id("workflow"), 1, vec![], vars).unwrap(),
        ),
    )
}

fn open(path: Input, read_only: Option<Input>) -> Result<Action, EditError> {
    let mut bindings = Bindings::default();
    bindings.inputs.insert("path".into(), path);
    if let Some(read_only) = read_only {
        bindings.inputs.insert("read_only".into(), read_only);
    }
    bindings.outputs.insert("session".into(), id("book"));
    Action::catalog("excel.open", 1, bindings)
}

fn list_sheets(target: &str) -> Action {
    Action::catalog(
        "excel.list_sheets",
        1,
        Bindings {
            inputs: [("session".into(), Input::Variable(id("book")))].into(),
            outputs: [("sheets".into(), id(target))].into(),
        },
    )
    .unwrap()
}

#[test]
fn excel_open_reference_creates_symbolic_local_and_list_sheets_retires_atomically() {
    let mut d = open_draft(false);
    let initial = snap(&d);
    for readonly in [
        None,
        Some(Input::Boolean(false)),
        Some(Input::Text("true".into())),
        Some(Input::Variable(id("path"))),
    ] {
        assert!(open(Input::Variable(id("path")), readonly).is_err());
    }
    let wrong_scope = Command::InsertActionWithLocals {
        slot: slot(&d, None, None),
        node_id: id("open"),
        action: open(
            Input::Variable(id("wrong_path")),
            Some(Input::Boolean(true)),
        )
        .unwrap(),
        variables: vec![workbook()],
    };
    assert_eq!(d.dispatch(wrong_scope), Err(EditError::InvalidScope));
    assert_eq!(snap(&d), initial);
    d.dispatch(Command::InsertActionWithLocals {
        slot: slot(&d, None, None),
        node_id: id("open"),
        action: open(Input::Variable(id("path")), Some(Input::Boolean(true))).unwrap(),
        variables: vec![workbook()],
    })
    .unwrap();
    assert_eq!(d.editor().undo_depth(), 1);
    assert_eq!(
        d.excel_session_summary().unwrap().unclosed_session_ids(),
        &[id("book")]
    );
    let opened = snap(&d);
    assert!(matches!(
        insert(&mut d, None, Some("open"), "forward", list_sheets("sheets")),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::MissingPriorCreate { .. }
        ))
    ));
    assert_eq!(
        insert(
            &mut d,
            Some("open"),
            None,
            "wrong",
            list_sheets("wrong_sheets")
        ),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        insert(
            &mut d,
            Some("open"),
            None,
            "input",
            list_sheets("input_sheets")
        ),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(snap(&d), opened);
    insert(&mut d, Some("open"), None, "list", list_sheets("sheets")).unwrap();
    let graph_before_close = draft_graph(&d);
    let wire = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("unclosed Open+List draft stays editable")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(
        reopened
            .excel_session_summary()
            .unwrap()
            .unclosed_session_ids(),
        &[id("book")]
    );
    let choices = lensweft_editor::workflow::excel_session_lifecycle::excel_sessions_before(
        reopened.editor().document(),
        &slot(&reopened, Some("open"), Some("list")),
    )
    .unwrap();
    assert_eq!(choices.readable_session_ids(), &[id("book")]);
    assert!(choices.closable_session_ids().is_empty());
    insert(&mut d, Some("list"), None, "close", close()).unwrap();
    assert!(d
        .excel_session_summary()
        .unwrap()
        .unclosed_session_ids()
        .is_empty());
    let closed = snap(&d);
    assert!(matches!(
        insert(&mut d, Some("close"), None, "after", list_sheets("sheets")),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::UseAfterClose { .. }
        ))
    ));
    assert!(matches!(
        insert(&mut d, Some("close"), None, "twice", close()),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::DuplicateClose { .. }
        ))
    ));
    assert!(matches!(
        insert(
            &mut d,
            Some("close"),
            None,
            "reopen",
            open(Input::Variable(id("path")), Some(Input::Boolean(true))).unwrap()
        ),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::DuplicateCreate { .. }
        ))
    ));
    assert!(matches!(
        d.dispatch(Command::MoveAction {
            slot: slot(&d, Some("open"), Some("list")),
            node_id: id("close")
        }),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::UseAfterClose { .. }
        ))
    ));
    assert!(matches!(
        d.dispatch(Command::DeleteAction {
            workflow: id("workflow"),
            revision: d.editor().document().revision(),
            scope: vec![],
            node_id: id("open")
        }),
        Err(EditError::ExcelSession(
            ExcelSessionIssue::MissingPriorCreate { .. }
        ))
    ));
    assert_eq!(snap(&d), closed);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(draft_graph(&d), graph_before_close);
    d.dispatch(Command::Undo).unwrap();
    d.dispatch(Command::Undo).unwrap();
    assert!(!d
        .editor()
        .document()
        .variables()
        .iter()
        .any(|v| v.id == id("book")));
    assert_eq!(d.editor().undo_depth(), 0);
}

#[test]
fn excel_open_existing_local_keeps_raw_literal_and_legacy_shapes_read_only() {
    let mut d = open_draft(true);
    let path = "  opaque/Đơn e\u{301}\tbook.xlsx  ";
    let choices = lensweft_editor::workflow::excel_session_lifecycle::excel_sessions_before(
        d.editor().document(),
        &slot(&d, None, None),
    )
    .unwrap();
    assert_eq!(choices.unbound_session_ids(), &[id("book")]);
    assert!(choices.readable_session_ids().is_empty());
    insert(
        &mut d,
        None,
        None,
        "open",
        open(Input::FilePath(path.into()), Some(Input::Boolean(true))).unwrap(),
    )
    .unwrap();
    assert_eq!(
        d.excel_session_summary().unwrap().unclosed_session_ids(),
        &[id("book")]
    );
    let wire = d.to_bytes().unwrap();
    let value: Value = serde_json::from_slice(&wire).unwrap();
    assert_eq!(value["body"][0]["inputs"]["path"]["value"]["value"], path);
    for policy in [
        None,
        Some(serde_json::json!({"kind":"literal","value":{"type":"Boolean","value":false}})),
        Some(serde_json::json!({"kind":"literal","value":{"type":"Text","value":"true"}})),
    ] {
        let mut invalid = value.clone();
        let input = invalid["body"][0]["inputs"].as_object_mut().unwrap();
        if let Some(policy) = policy {
            input.insert("read_only".into(), policy);
        } else {
            input.remove("read_only");
        }
        let original = serde_json::to_vec_pretty(&invalid).unwrap();
        let OpenedWorkflow::ReadOnly(retained) = decode(&original).unwrap() else {
            panic!("historical unsupported Open must remain read-only")
        };
        assert_eq!(retained.original_bytes(), original);
    }
}
