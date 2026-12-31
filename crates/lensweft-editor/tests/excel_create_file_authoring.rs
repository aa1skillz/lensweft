//! #65 inert Editor authoring evidence. No workbook, filesystem access, or dispatch to Runtime.

use lensweft_catalog::{
    availability, resolve, Availability, Choices, Effect, FieldType, Kind, Role,
};
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, ReadOnlyReason, WorkflowDraft, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

mod own_result;

const ACTION: &str = "excel.create_file";
const PATH: &str = "  opaque/Đơn hàng.xlsx  ";
const SHEET: &str = "  'Ba\u{301}o cáo'  ";

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn variable(key: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(key),
        name: "Same display".into(),
        ty,
        scope,
    }
}

fn draft() -> WorkflowDraft {
    let declarations = [
        ("source_table", Scalar::DataTable, Scope::Input),
        ("source_path", Scalar::FilePath, Scope::Input),
        ("wrong_path", Scalar::Text, Scope::Input),
        ("name", Scalar::Text, Scope::Input),
        ("local_table", Scalar::DataTable, Scope::Local),
        ("output_table", Scalar::DataTable, Scope::Output),
        ("local_file", Scalar::FilePath, Scope::Local),
        ("output_file", Scalar::FilePath, Scope::Output),
        ("wrong_result", Scalar::Text, Scope::Output),
    ]
    .map(|(key, ty, scope)| variable(key, ty, scope));
    WorkflowDraft::new(
        "Synthetic Excel Create File",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("excel_create_file_witness"),
                7,
                vec![],
                declarations.into(),
            )
            .unwrap(),
        ),
    )
}

fn literal_path() -> Input {
    Input::FilePath(PATH.into())
}

fn exact(path: Input, sheet: &str, result: &str) -> Bindings {
    Bindings {
        inputs: [
            ("table".into(), Input::Variable(id("source_table"))),
            ("path".into(), path),
            ("sheet".into(), Input::Text(sheet.into())),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(result))].into(),
    }
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("excel_create_file_witness"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("emit"),
        action,
    }
}

fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("the exact inert Excel file profile must reopen editable");
    };
    draft
}

#[test]
fn create_file_pins_signed_directed_fields_without_runtime_authority() {
    let entry = resolve(ACTION, Some(1)).unwrap();
    let Kind::Action(definition) = &entry.kind else {
        panic!("expected the existing signed action");
    };
    assert_eq!(definition.version, 1);
    assert_eq!(definition.effect, Effect::Conditional);
    assert_eq!(definition.capabilities, ["file.write"]);
    assert_eq!(availability(ACTION, Some(1)), Availability::Unsupported);
    let shape = [
        (
            Role::Input,
            "table",
            FieldType::DataTable,
            Choices::Unspecified,
        ),
        (
            Role::Input,
            "path",
            FieldType::FilePath,
            Choices::Unspecified,
        ),
        (Role::Input, "sheet", FieldType::Text, Choices::Unspecified),
        (
            Role::Input,
            "collision",
            FieldType::Text,
            Choices::Unconfirmed,
        ),
        (
            Role::Output,
            "file",
            FieldType::FilePath,
            Choices::Unspecified,
        ),
    ];
    assert_eq!(definition.fields.len(), shape.len());
    for (field, (role, key, ty, choices)) in definition.fields.iter().zip(shape) {
        assert_eq!(
            (
                &field.role,
                field.key,
                &field.ty,
                field.required,
                &field.choices
            ),
            (&role, key, &ty, true, &choices),
        );
    }
}

#[test]
fn create_file_round_trips_approved_literals_and_references_then_undoes_once() {
    let multibyte_sheet = "\u{1f4c4}".repeat(31);
    let exact_path_limit = format!(" {} ", "\u{e9}".repeat(511));
    assert_eq!(exact_path_limit.len(), 1024);
    for (path, wire, sheet) in [
        (
            Input::FilePath(exact_path_limit.clone()),
            json!({"kind":"literal","value":{"type":"FilePath","value":exact_path_limit}}),
            SHEET,
        ),
        (
            literal_path(),
            json!({"kind":"literal","value":{"type":"FilePath","value":PATH}}),
            SHEET,
        ),
        (
            Input::Variable(id("source_path")),
            json!({"kind":"variable","id":"source_path"}),
            multibyte_sheet.as_str(),
        ),
    ] {
        for destination in ["local_file", "output_file"] {
            let mut draft = draft();
            let initial = draft.to_bytes().unwrap();
            let history = draft.editor().history_state();
            let before: Value = serde_json::from_slice(&initial).unwrap();
            let action = Action::catalog(ACTION, 1, exact(path.clone(), sheet, destination))
                .expect("approved v1 constructor path");
            draft.dispatch(insert(action, 7)).unwrap();
            let actual = draft.to_bytes().unwrap();
            let node = json!({
                "kind":"action","id":"emit","action":ACTION,"version":1,
                "inputs":{
                    "table":{"kind":"variable","id":"source_table"},
                    "path":wire.clone(),
                    "sheet":{"kind":"literal","value":{"type":"Text","value":sheet}},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
                },
                "outputs":{"file":destination}
            });
            let mut expected = before.clone();
            expected["body"] = json!([node]);
            expected["revision"] = json!(8);
            assert_eq!(serde_json::from_slice::<Value>(&actual).unwrap(), expected);
            assert_eq!(editable(&actual).to_bytes().unwrap(), actual);
            assert_eq!(draft.editor().undo_depth(), 1);
            draft.dispatch(Command::Undo).unwrap();
            let mut undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
            assert_eq!(undone["revision"], 9);
            undone["revision"] = before["revision"].clone();
            assert_eq!(undone, before);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }
}

#[test]
fn create_file_rejects_missing_wrong_directed_or_unapproved_modes() {
    let canonical = exact(literal_path(), SHEET, "output_file");
    assert!(Action::catalog(ACTION, 2, canonical.clone()).is_err());
    for foreign in ["excel.read_file", "excel.open", "csv.write"] {
        assert!(Action::catalog(foreign, 1, canonical.clone()).is_err());
    }
    for key in ["table", "path", "sheet", "collision"] {
        let mut attempt = canonical.clone();
        attempt.inputs.remove(key);
        assert!(
            Action::catalog(ACTION, 1, attempt).is_err(),
            "missing {key}"
        );
    }
    let mut wrong_role = canonical.clone();
    wrong_role.outputs.remove("file");
    wrong_role.inputs.insert("file".into(), literal_path());
    assert!(Action::catalog(ACTION, 1, wrong_role).is_err());
    let mut extra = canonical.clone();
    extra.outputs.insert("sheet".into(), id("output_file"));
    assert!(Action::catalog(ACTION, 1, extra).is_err());
    for (key, incorrect) in [
        ("table", Input::Text("source_table".into())),
        ("path", Input::Text(PATH.into())),
        ("path", Input::FolderPath(PATH.into())),
        ("path", Input::FilePath("\u{a0}\t ".into())),
        ("path", Input::FilePath("\u{e9}".repeat(513))),
        ("sheet", Input::Variable(id("name"))),
        ("collision", Input::Variable(id("name"))),
        ("collision", Input::Text("FAIL".into())),
        ("collision", Input::Text("fail ".into())),
        ("collision", Input::Text("overwrite".into())),
        ("overwrite", Input::Boolean(false)),
    ] {
        let mut attempt = canonical.clone();
        attempt.inputs.insert(key.into(), incorrect);
        assert!(
            Action::catalog(ACTION, 1, attempt).is_err(),
            "invalid {key}"
        );
    }
    for invalid in [
        String::new(),
        " \u{a0} ".into(),
        "\u{1f4c4}".repeat(32),
        "x\0y".into(),
        "x\ny".into(),
        "x\u{85}y".into(),
    ]
    .into_iter()
    .chain("[]:*?/\\".chars().map(|ch| format!("Sheet{ch}One")))
    {
        assert!(
            Action::catalog(ACTION, 1, exact(literal_path(), &invalid, "output_file")).is_err(),
            "invalid sheet {invalid:?}",
        );
    }
    let exact_path_limit = Input::FilePath("\u{e9}".repeat(512));
    assert!(Action::catalog(ACTION, 1, exact(exact_path_limit, SHEET, "output_file")).is_ok());
}

#[test]
fn create_file_scope_alias_and_stale_leave_exact_original_state() {
    let mut draft = draft();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let canonical = || exact(literal_path(), SHEET, "output_file");
    assert!(matches!(
        Action::catalog(
            ACTION,
            1,
            exact(Input::Variable(id("source_path")), SHEET, "source_path")
        ),
        Err(EditError::InvalidBinding)
    ));
    let mut denied = vec![
        (
            exact(Input::Variable(id("local_file")), SHEET, "output_file"),
            EditError::InvalidScope,
        ),
        (
            exact(Input::Variable(id("wrong_path")), SHEET, "output_file"),
            EditError::InvalidBinding,
        ),
        (
            exact(Input::Variable(id("retired")), SHEET, "output_file"),
            EditError::InvalidScope,
        ),
        (
            exact(literal_path(), SHEET, "source_path"),
            EditError::InvalidScope,
        ),
        (
            exact(literal_path(), SHEET, "wrong_result"),
            EditError::InvalidBinding,
        ),
        (
            exact(literal_path(), SHEET, "retired"),
            EditError::InvalidScope,
        ),
    ];
    for (target, cause) in [
        ("local_table", EditError::InvalidScope),
        ("output_table", EditError::InvalidScope),
        ("source_path", EditError::InvalidBinding),
        ("retired", EditError::InvalidScope),
    ] {
        let mut candidate = canonical();
        candidate
            .inputs
            .insert("table".into(), Input::Variable(id(target)));
        denied.push((candidate, cause));
    }
    for (candidate, cause) in denied {
        let action = Action::catalog(ACTION, 1, candidate).expect("references pass shape only");
        assert_eq!(draft.dispatch(insert(action, 7)), Err(cause));
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    let action = Action::catalog(ACTION, 1, canonical()).unwrap();
    assert_eq!(
        draft.dispatch(insert(action, 6)),
        Err(EditError::StaleRevision {
            expected: 6,
            actual: 7
        })
    );
    let prospective = "unused_local";
    let action = Action::catalog(ACTION, 1, exact(literal_path(), SHEET, prospective)).unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(7),
            node_id: id("emit"),
            action,
            variables: vec![Variable {
                name: "New result".into(),
                ..variable(prospective, Scalar::FilePath, Scope::Local)
            }],
        },
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);

    let action = Action::catalog(ACTION, 1, canonical()).unwrap();
    draft.dispatch(insert(action, 7)).unwrap();
    let inserted = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch(Command::SetBinding {
            workflow: id("excel_create_file_witness"),
            revision: 8,
            node_id: id("emit"),
            binding: Binding::Field {
                action: ACTION.into(),
                version: 1,
                change: Change::Input {
                    key: "path".into(),
                    value: Some(Input::Variable(id("source_path"))),
                },
            },
        }),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.to_bytes().unwrap(), inserted);
    assert_eq!(draft.editor().document().revision(), 8);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[test]
fn create_file_import_never_upgrades_unapproved_sheet_or_collision() {
    let mut draft = draft();
    let action = Action::catalog(ACTION, 1, exact(literal_path(), SHEET, "output_file")).unwrap();
    draft.dispatch(insert(action, 7)).unwrap();
    let wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    // A correctly tagged FilePath of 1025 decoded UTF-8 bytes is structurally
    // valid wire, but outside this exact profile.
    let too_long = format!("{}x", "\u{e9}".repeat(512));
    assert_eq!(too_long.len(), 1025);
    for (field, invalid) in [
        ("sheet", "bad/name"),
        ("collision", "overwrite"),
        ("path", &too_long),
    ] {
        let mut poisoned = wire.clone();
        poisoned["body"][0]["inputs"][field]["value"]["value"] = json!(invalid);
        let original = serde_json::to_vec_pretty(&poisoned).unwrap();
        let OpenedWorkflow::ReadOnly(view) = decode(&original).unwrap() else {
            panic!("unapproved but well-shaped authoring must not be made editable");
        };
        assert!(matches!(
            view.reason(),
            ReadOnlyReason::UnsupportedV1("action fields")
        ));
        assert_eq!(view.original_bytes(), original.as_slice());
    }
}

#[test]
fn create_file_checked_encoder_admits_exact_cap_and_refuses_next_byte_atomically() {
    let candidate =
        || Action::catalog(ACTION, 1, exact(literal_path(), SHEET, "output_file")).unwrap();
    let blank: Value = serde_json::from_slice(&draft().to_bytes().unwrap()).unwrap();
    let mut saved = draft();
    saved.dispatch(insert(candidate(), 7)).unwrap();
    let actual: Value = serde_json::from_slice(&saved.to_bytes().unwrap()).unwrap();
    let room = MAX_WORKFLOW_BYTES - serde_json::to_vec(&actual).unwrap().len();
    let prepared = |length| {
        let mut initial = blank.clone();
        initial["name"] = json!(blank["name"].as_str().unwrap().to_owned() + &"X".repeat(length));
        editable(&serde_json::to_vec(&initial).unwrap())
    };
    let mut fits = prepared(room);
    fits.dispatch_with_diagnostic(insert(candidate(), 7))
        .unwrap();
    let at_limit = fits.to_bytes().unwrap();
    assert_eq!(at_limit.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(editable(&at_limit).to_bytes().unwrap(), at_limit);
    assert_eq!(fits.editor().undo_depth(), 1);

    let mut over = prepared(room + 1);
    let before = over.to_bytes().unwrap();
    let history = over.editor().history_state();
    assert!(before.len() < MAX_WORKFLOW_BYTES);
    assert_eq!(
        over.dispatch_with_diagnostic(insert(candidate(), 7)),
        Err(DraftEditError::WireTooLarge),
    );
    assert_eq!(over.to_bytes().unwrap(), before);
    assert_eq!(over.editor().history_state(), history);
    assert_eq!(over.editor().undo_depth(), 0);
}

#[test]
fn create_file_named_factory_reuses_exact_catalog_rows_and_checks_declared_ids() {
    use lensweft_editor::excel_create_file_v1_fields;

    let canonical = resolve(ACTION, Some(1)).unwrap();
    let Kind::Action(descriptor) = &canonical.kind else {
        panic!("signed action");
    };
    let resolved = excel_create_file_v1_fields().unwrap();
    assert_eq!(descriptor.fields.len(), resolved.len());
    assert!(resolved
        .into_iter()
        .zip(descriptor.fields)
        .all(|(selected, same)| std::ptr::eq(selected, same)));
    let draft = draft();
    let variables = draft.editor().document().variables();
    let valid = exact(Input::Variable(id("source_path")), SHEET, "output_file");
    assert_eq!(
        Action::excel_create_file_v1(valid.clone(), variables).unwrap(),
        Action::catalog(ACTION, 1, valid.clone()).unwrap(),
    );
    for invalid in [
        exact(Input::Variable(id("source_path")), SHEET, "source_path"),
        exact(Input::Variable(id("local_file")), SHEET, "output_file"),
        exact(literal_path(), SHEET, "source_path"),
        exact(literal_path(), SHEET, "wrong_result"),
        exact(literal_path(), SHEET, "absent_result"),
    ] {
        assert!(Action::excel_create_file_v1(invalid, variables).is_err());
    }
    let mut duplicate = variables.to_vec();
    duplicate.push(variable("source_table", Scalar::DataTable, Scope::Input));
    assert!(Action::excel_create_file_v1(valid.clone(), &duplicate).is_err());
    let mut duplicate = variables.to_vec();
    duplicate.push(variable("output_file", Scalar::FilePath, Scope::Output));
    assert!(Action::excel_create_file_v1(valid, &duplicate).is_err());
}
