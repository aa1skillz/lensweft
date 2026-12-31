//! Inert authoring only. No workbook is opened, selected, or dispatched.

use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

mod own_result;

const EXCEL: &str = "excel.read_file";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn variable(id_str: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(id_str),
        name: id_str.into(),
        ty,
        scope,
    }
}

fn editor() -> EditorSession {
    EditorSession::new(
        WorkflowDocument::with_variables(
            id("excel_authoring"),
            7,
            vec![],
            vec![
                variable("source", Scalar::FilePath, Scope::Input),
                variable("sheet_name", Scalar::Text, Scope::Input),
                variable("range_text", Scalar::Text, Scope::Input),
                variable("private_path", Scalar::FilePath, Scope::Local),
                variable("rows", Scalar::DataTable, Scope::Local),
                variable("published_rows", Scalar::DataTable, Scope::Output),
                variable("input_rows", Scalar::DataTable, Scope::Input),
                variable("wrong_type", Scalar::Text, Scope::Output),
            ],
        )
        .unwrap(),
    )
}

fn literal(range: Option<&str>) -> Bindings {
    let mut inputs = [
        (
            "path".into(),
            Input::FilePath("  fixture/Đơn.xlsx  ".into()),
        ),
        ("sheet".into(), Input::Text("  Giao dịch ".into())),
    ]
    .into_iter()
    .collect::<std::collections::BTreeMap<_, _>>();
    if let Some(range) = range {
        inputs.insert("range".into(), Input::Text(range.into()));
    }
    Bindings {
        inputs,
        outputs: [("table".into(), id("rows"))].into(),
    }
}

fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("excel_authoring"),
        revision: 7,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: slot(),
        node_id: id("read"),
        action,
    }
}

fn read(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("expected an editable inert Excel authoring draft")
    };
    draft
}

#[test]
fn excel_read_written_bindings_round_trip_without_dispatch_or_range_invention() {
    assert_eq!(availability(EXCEL, Some(1)), Availability::Unsupported);
    for range in [None, Some(""), Some("  $B$2:D9  ")] {
        let mut draft = WorkflowDraft::new("Inert Excel", editor());
        let before = draft.editor().document().clone();
        let history = draft.editor().history_state();
        let bindings = literal(range);
        draft
            .dispatch(insert(Action::catalog(EXCEL, 1, bindings.clone()).unwrap()))
            .unwrap();
        let wire = draft.to_bytes().unwrap();
        let parsed: Value = serde_json::from_slice(&wire).unwrap();
        let step = &parsed["body"][0];
        assert_eq!(step["action"], EXCEL);
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"]["path"]["value"]["value"],
            "  fixture/Đơn.xlsx  "
        );
        assert_eq!(step["inputs"]["sheet"]["value"]["value"], "  Giao dịch ");
        assert_eq!(
            step["inputs"].get("range").cloned(),
            range.map(|value| json!({"kind":"literal","value":{"type":"Text","value":value}}))
        );
        assert_eq!(step["outputs"]["table"], "rows");
        assert_eq!(read(&wire).to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().document().body(), before.body());
        assert_eq!(draft.editor().document().variables(), before.variables());
    }
}

#[test]
fn excel_read_reference_authoring_keeps_stable_scoped_types() {
    let inputs = [
        ("path".into(), Input::Variable(id("source"))),
        ("sheet".into(), Input::Variable(id("sheet_name"))),
        ("range".into(), Input::Variable(id("range_text"))),
    ];
    let mut draft = WorkflowDraft::new("Reference Excel", editor());
    let mut bindings = Bindings {
        inputs: inputs.into(),
        outputs: [("table".into(), id("published_rows"))].into(),
    };
    draft
        .dispatch(insert(Action::catalog(EXCEL, 1, bindings.clone()).unwrap()))
        .unwrap();
    let bytes = draft.to_bytes().unwrap();
    let wire: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        wire["body"][0]["inputs"],
        json!({"path":{"kind":"variable","id":"source"},"sheet":{"kind":"variable","id":"sheet_name"},
               "range":{"kind":"variable","id":"range_text"}})
    );
    assert_eq!(wire["body"][0]["outputs"]["table"], "published_rows");
    assert_eq!(read(&bytes).to_bytes().unwrap(), bytes);

    for (field, variable, expected) in [
        ("path", "private_path", EditError::InvalidScope),
        ("path", "sheet_name", EditError::InvalidBinding),
        ("sheet", "source", EditError::InvalidBinding),
        ("range", "missing", EditError::InvalidScope),
        ("table", "input_rows", EditError::InvalidScope),
        ("table", "wrong_type", EditError::InvalidBinding),
    ] {
        let mut invalid = editor();
        let before = invalid.document().clone();
        let history = invalid.history_state();
        let mut attempt = bindings.clone();
        if field == "table" {
            attempt.outputs.insert(field.into(), id(variable));
        } else {
            attempt
                .inputs
                .insert(field.into(), Input::Variable(id(variable)));
        }
        assert_eq!(
            invalid.dispatch(insert(Action::catalog(EXCEL, 1, attempt).unwrap())),
            Err(expected)
        );
        assert_eq!(invalid.document(), &before);
        assert_eq!(invalid.history_state(), history);
        assert_eq!(invalid.undo_depth(), 0);
    }
    bindings.outputs.insert("table".into(), id("new_rows"));
    let draft = WorkflowDraft::new("No inline output declaration", editor());
    let before = draft.to_bytes().unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(),
            node_id: id("read"),
            action: Action::catalog(EXCEL, 1, bindings).unwrap(),
            variables: vec![variable("new_rows", Scalar::DataTable, Scope::Local)],
        },
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn excel_read_rejects_blank_required_wrong_direction_and_other_actions() {
    assert_eq!(
        Action::catalog(EXCEL, 2, literal(None)),
        Err(EditError::InvalidBinding)
    );
    for (field, value) in [
        ("path", Some(Input::Text("a.xlsx".into()))),
        ("path", Some(Input::FilePath("   ".into()))),
        ("sheet", Some(Input::Text("\t ".into()))),
        ("sheet", None),
        ("range", Some(Input::Boolean(true))),
        ("table", Some(Input::Text("rows".into()))),
    ] {
        let mut bindings = literal(None);
        if let Some(value) = value {
            bindings.inputs.insert(field.into(), value);
        } else {
            bindings.inputs.remove(field);
        }
        assert_eq!(
            Action::catalog(EXCEL, 1, bindings),
            Err(EditError::InvalidBinding)
        );
    }
    for action in ["excel.read_range", "excel.create_file", "csv.write"] {
        assert_eq!(
            Action::catalog(action, 1, literal(None)),
            Err(EditError::InvalidBinding)
        );
    }
}

#[test]
fn excel_read_cannot_publish_unpersistable_insert_or_later_rebind() {
    let full = |draft: &WorkflowDraft| {
        let mut wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        let missing = MAX_WORKFLOW_BYTES - serde_json::to_vec(&wire).unwrap().len();
        wire["name"] = json!("x".repeat(missing));
        let full = serde_json::to_vec(&wire).unwrap();
        assert_eq!(full.len(), MAX_WORKFLOW_BYTES);
        read(&full)
    };
    let action = Action::catalog(EXCEL, 1, literal(None)).unwrap();
    let mut small = WorkflowDraft::new("", editor());
    let mut draft = full(&small);
    let before = draft.to_bytes().unwrap();
    assert_eq!(
        draft.dispatch_with_diagnostic(insert(action.clone())),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);

    small.dispatch(insert(action)).unwrap();
    let mut draft = full(&small);
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let edit = Command::SetBinding {
        workflow: id("excel_authoring"),
        revision: 8,
        node_id: id("read"),
        binding: Binding::Field {
            action: EXCEL.into(),
            version: 1,
            change: Change::Output {
                key: "table".into(),
                value: Some(id("published_rows")),
            },
        },
    };
    assert_eq!(
        draft.dispatch_with_diagnostic(edit),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn excel_read_saved_table_and_unauthorized_edits_preserve_draft() {
    let mut draft = WorkflowDraft::new("Existing declarations", editor());
    draft
        .dispatch(insert(
            Action::catalog(EXCEL, 1, literal(Some(""))).unwrap(),
        ))
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let prior_history = draft.editor().history_state();
    let prior_depth = draft.editor().undo_depth();
    let command = |change| Command::SetBinding {
        workflow: id("excel_authoring"),
        revision: 8,
        node_id: id("read"),
        binding: Binding::Field {
            action: EXCEL.into(),
            version: 1,
            change,
        },
    };
    for change in [
        Change::Input {
            key: "path".into(),
            value: None,
        },
        Change::Input {
            key: "sheet".into(),
            value: None,
        },
        Change::Input {
            key: "sheet".into(),
            value: Some(Input::Text("  ".into())),
        },
        Change::Input {
            key: "range".into(),
            value: Some(Input::Boolean(false)),
        },
        Change::Output {
            key: "table".into(),
            value: None,
        },
        Change::Output {
            key: "table".into(),
            value: Some(id("input_rows")),
        },
        Change::Output {
            key: "table".into(),
            value: Some(id("wrong_type")),
        },
    ] {
        assert!(draft.dispatch(command(change)).is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), prior_history);
        assert_eq!(draft.editor().undo_depth(), prior_depth);
    }
    draft
        .dispatch(command(Change::Output {
            key: "table".into(),
            value: Some(id("published_rows")),
        }))
        .unwrap();
    let bytes = draft.to_bytes().unwrap();
    let mut expected: Value = serde_json::from_slice(&before).unwrap();
    expected["revision"] = json!(9);
    expected["body"][0]["outputs"]["table"] = json!("published_rows");
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    assert_eq!(read(&bytes).to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().undo_depth(), prior_depth + 1);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), prior_history);
    assert_eq!(draft.editor().undo_depth(), prior_depth);
    let mut expected: Value = serde_json::from_slice(&before).unwrap();
    expected["revision"] = json!(10);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        expected
    );
}

#[test]
fn excel_read_saved_optional_range_exactly_distinguishes_empty_absent_and_stable_reference() {
    let mut draft = WorkflowDraft::new("Exact worksheet and range", editor());
    draft
        .dispatch(insert(Action::catalog(EXCEL, 1, literal(None)).unwrap()))
        .unwrap();
    let initial = draft.to_bytes().unwrap();
    let scope_before = draft.editor().document().variables().to_vec();
    let before: Value = serde_json::from_slice(&initial).unwrap();
    assert!(before["body"][0]["inputs"].get("range").is_none());
    let command = |revision, key: &str, value| Command::SetBinding {
        workflow: id("excel_authoring"),
        revision,
        node_id: id("read"),
        binding: Binding::Field {
            action: EXCEL.into(),
            version: 1,
            change: Change::Input {
                key: key.into(),
                value,
            },
        },
    };
    draft
        .dispatch(command(8, "range", Some(Input::Text(String::new()))))
        .unwrap();
    let empty = draft.to_bytes().unwrap();
    let empty_wire: Value = serde_json::from_slice(&empty).unwrap();
    assert_eq!(
        empty_wire["body"][0]["inputs"]["range"],
        json!({"kind":"literal","value":{"type":"Text","value":""}})
    );
    assert_eq!(read(&empty).to_bytes().unwrap(), empty);
    let opaque = "  $R$2:C10\t\r\nSổ cái  ";
    draft
        .dispatch(command(9, "range", Some(Input::Text(opaque.into()))))
        .unwrap();
    let opaque_bytes = draft.to_bytes().unwrap();
    let opaque_wire: Value = serde_json::from_slice(&opaque_bytes).unwrap();
    assert_eq!(
        opaque_wire["body"][0]["inputs"]["range"]["value"]["value"],
        opaque
    );
    assert_eq!(read(&opaque_bytes).to_bytes().unwrap(), opaque_bytes);
    assert!(draft
        .dispatch(command(
            10,
            "sheet",
            Some(Input::Variable(id("private_path")))
        ))
        .is_err());
    assert_eq!(draft.to_bytes().unwrap(), opaque_bytes);
    draft
        .dispatch(command(
            10,
            "sheet",
            Some(Input::Variable(id("sheet_name"))),
        ))
        .unwrap();
    let kept_history = draft.editor().history_state();
    draft.dispatch(command(11, "range", None)).unwrap();
    let final_bytes = draft.to_bytes().unwrap();
    let final_wire: Value = serde_json::from_slice(&final_bytes).unwrap();
    assert!(final_wire["body"][0]["inputs"].get("range").is_none());
    assert_eq!(
        final_wire["body"][0]["inputs"]["sheet"],
        json!({"kind":"variable","id":"sheet_name"})
    );
    assert_eq!(
        final_wire["body"][0]["inputs"]["path"],
        before["body"][0]["inputs"]["path"]
    );
    assert_eq!(
        final_wire["body"][0]["outputs"],
        before["body"][0]["outputs"]
    );
    assert_eq!(draft.editor().document().variables(), scope_before);
    assert_eq!(read(&final_bytes).to_bytes().unwrap(), final_bytes);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), kept_history);
    let undo: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(undo["body"][0]["inputs"]["range"]["value"]["value"], opaque);
}

#[test]
fn excel_read_saved_path_is_exact_and_bounded_before_transaction() {
    let cmd = |revision, value| Command::SetBinding {
        workflow: id("excel_authoring"),
        revision,
        node_id: id("read"),
        binding: Binding::Field {
            action: EXCEL.into(),
            version: 1,
            change: Change::Input {
                key: "path".into(),
                value,
            },
        },
    };
    let mut draft = WorkflowDraft::new("", editor());
    let action = Action::catalog(EXCEL, 1, literal(Some(""))).unwrap();
    draft.dispatch(insert(action)).unwrap();
    let initial = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    for rejected in [
        cmd(8, None),
        cmd(8, Some(Input::FilePath("\t ".into()))),
        cmd(8, Some(Input::Text("wrong scalar.xlsx".into()))),
        cmd(8, Some(Input::Variable(id("private_path")))),
        cmd(8, Some(Input::Variable(id("sheet_name")))),
        cmd(7, Some(Input::Variable(id("source")))),
    ] {
        assert!(draft.dispatch(rejected).is_err());
        assert_eq!(draft.to_bytes().unwrap(), initial);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 1);
    }
    let mut limit: Value = serde_json::from_slice(&initial).unwrap();
    let padding = MAX_WORKFLOW_BYTES - serde_json::to_vec(&limit).unwrap().len();
    limit["name"] = json!("x".repeat(padding));
    let mut full = read(&serde_json::to_vec(&limit).unwrap());
    let full_bytes = full.to_bytes().unwrap();
    assert_eq!(full_bytes.len(), MAX_WORKFLOW_BYTES);
    let full_history = full.editor().history_state();
    assert_eq!(
        full.dispatch_with_diagnostic(cmd(8, Some(Input::FilePath("x".repeat(100))))),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(full.to_bytes().unwrap(), full_bytes);
    assert_eq!(full.editor().history_state(), full_history);
    assert_eq!(full.editor().undo_depth(), 0);

    draft
        .dispatch(cmd(8, Some(Input::Variable(id("source")))))
        .unwrap();
    let reference = draft.to_bytes().unwrap();
    let mut expected: Value = serde_json::from_slice(&initial).unwrap();
    expected["revision"] = json!(9);
    expected["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"source"});
    assert_eq!(
        serde_json::from_slice::<Value>(&reference).unwrap(),
        expected
    );
    assert_eq!(read(&reference).to_bytes().unwrap(), reference);
    let literal = "  opaque/Đơn\u{0301}\t\r\n.xlsx  ";
    draft
        .dispatch(cmd(9, Some(Input::FilePath(literal.into()))))
        .unwrap();
    let exact = draft.to_bytes().unwrap();
    expected["revision"] = json!(10);
    expected["body"][0]["inputs"]["path"] =
        json!({"kind":"literal","value":{"type":"FilePath","value":literal}});
    assert_eq!(serde_json::from_slice::<Value>(&exact).unwrap(), expected);
    assert_eq!(read(&exact).to_bytes().unwrap(), exact);
    assert_eq!(draft.editor().undo_depth(), 3);
    draft.dispatch(Command::Undo).unwrap();
    let mut expected: Value = serde_json::from_slice(&reference).unwrap();
    expected["revision"] = json!(11);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        expected
    );
    assert_eq!(draft.editor().undo_depth(), 2);
}
