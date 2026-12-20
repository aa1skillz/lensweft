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

const ACTION: &str = "csv.write";

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn draft() -> WorkflowDraft {
    let variables = [
        ("rows_in", Scalar::DataTable, Scope::Input),
        ("rows_local", Scalar::DataTable, Scope::Local),
        ("path_in", Scalar::FilePath, Scope::Input),
        ("path_local", Scalar::FilePath, Scope::Local),
        ("path_out", Scalar::FilePath, Scope::Output),
        ("text_out", Scalar::Text, Scope::Output),
        ("text_in", Scalar::Text, Scope::Input),
    ]
    .map(|(key, ty, scope)| Variable {
        id: id(key),
        name: "Duplicate display name".into(),
        ty,
        scope,
    })
    .into();
    WorkflowDraft::new(
        "Synthetic CSV Write",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("csv_write_authoring_witness"),
                7,
                vec![],
                variables,
            )
            .unwrap(),
        ),
    )
}

fn selected_path() -> Input {
    Input::FilePath("  ./opaque/../Tên tệp.csv  ".into())
}

fn exact(path: Input, result: &str) -> Bindings {
    Bindings {
        inputs: [
            ("table".into(), Input::Variable(id("rows_in"))),
            ("path".into(), path),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(result))].into(),
    }
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("csv_write_authoring_witness"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("export_step"),
        action,
    }
}

fn assert_unmodified(draft: &WorkflowDraft, bytes: &[u8]) {
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn csv_write_roundtrips_exact_authoring_only_literal_and_reference_profiles() {
    let descriptor = resolve(ACTION, Some(1)).unwrap();
    let Kind::Action(definition) = &descriptor.kind else {
        panic!("canonical CSV Write must be an action")
    };
    assert_eq!(definition.effect, Effect::Conditional);
    assert_eq!(definition.capabilities, ["file.write"]);
    assert_eq!(availability(ACTION, Some(1)), Availability::Unsupported);
    let expected = [
        (
            Role::Input,
            "table",
            FieldType::DataTable,
            true,
            Choices::Unspecified,
        ),
        (
            Role::Input,
            "path",
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
        (
            Role::Input,
            "collision",
            FieldType::Text,
            true,
            Choices::Unconfirmed,
        ),
        (
            Role::Input,
            "delimiter",
            FieldType::Text,
            false,
            Choices::Unspecified,
        ),
        (
            Role::Output,
            "file",
            FieldType::FilePath,
            true,
            Choices::Unspecified,
        ),
    ];
    assert_eq!(definition.fields.len(), expected.len());
    for (field, (role, key, kind, required, choices)) in definition.fields.iter().zip(expected) {
        assert_eq!(
            (
                &field.role,
                field.key,
                &field.ty,
                field.required,
                &field.choices
            ),
            (&role, key, &kind, required, &choices),
        );
    }

    let literal = selected_path();
    let Input::FilePath(raw_path) = &literal else {
        unreachable!()
    };
    // The approved CSV profile preserves the opaque path without inheriting
    // a length rule from another action's profile.
    let long_path = "x".repeat(1025);
    for (path, tagged_path) in [
        (
            Input::FilePath(long_path.clone()),
            json!({"kind":"literal","value":{"type":"FilePath","value":long_path}}),
        ),
        (
            literal.clone(),
            json!({"kind":"literal","value":{"type":"FilePath","value":raw_path}}),
        ),
        (
            Input::Variable(id("path_in")),
            json!({"kind":"variable","id":"path_in"}),
        ),
    ] {
        for result in ["path_local", "path_out"] {
            let mut draft = draft();
            let before: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
            let action = Action::catalog(ACTION, 1, exact(path.clone(), result)).unwrap();
            draft.dispatch(insert(action, 7)).unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            let bytes = draft.to_bytes().unwrap();
            let wire: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(wire["revision"], 8);
            assert_eq!(wire["variables"], before["variables"]);
            assert_eq!(wire["resources"], before["resources"]);
            let [step] = wire["body"].as_array().unwrap().as_slice() else {
                panic!("one inert step")
            };
            assert_eq!(step["action"], ACTION);
            assert_eq!(step["version"], 1);
            assert_eq!(
                step["inputs"],
                json!({
                    "table":{"kind":"variable","id":"rows_in"},
                    "path":tagged_path,
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
                })
            );
            assert_eq!(step["outputs"], json!({"file":result}));
            let Ok(OpenedWorkflow::Editable(reopened)) = decode(&bytes) else {
                panic!("exact approved CSV Write must reopen as an authored draft");
            };
            assert_eq!(reopened.to_bytes().unwrap(), bytes);
            draft.dispatch(Command::Undo).unwrap();
            let mut restored: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
            assert_eq!(restored["revision"], 9);
            restored["revision"] = before["revision"].clone();
            assert_eq!(restored, before);
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }
}

#[test]
fn csv_write_refuses_forged_modes_aliases_and_stale_or_prospective_destinations() {
    let mut draft = draft();
    let before = draft.to_bytes().unwrap();
    let canonical = exact(selected_path(), "path_out");
    assert!(Action::catalog(ACTION, 2, canonical.clone()).is_err());
    assert!(Action::catalog("Write CSV", 1, canonical.clone()).is_err());
    for rejected in [
        None,
        Some(Input::Text("FAIL".into())),
        Some(Input::Text("fail ".into())),
        Some(Input::Text("fail_if_exists".into())),
        Some(Input::Text("replace".into())),
        Some(Input::Variable(id("text_in"))),
    ] {
        let mut bindings = canonical.clone();
        bindings.inputs.remove("collision");
        if let Some(value) = rejected {
            bindings.inputs.insert("collision".into(), value);
        }
        assert!(Action::catalog(ACTION, 1, bindings).is_err());
    }
    for unexpected in [
        Input::Text(String::new()),
        Input::Text(",".into()),
        Input::Text("\t".into()),
        Input::Variable(id("text_in")),
    ] {
        let mut bindings = canonical.clone();
        bindings.inputs.insert("delimiter".into(), unexpected);
        assert!(Action::catalog(ACTION, 1, bindings).is_err());
    }
    for (field, invalid) in [
        ("path", Input::Text("looks like a file".into())),
        ("path", Input::FilePath(" \t\n ".into())),
        ("table", Input::Text("looks like a table".into())),
    ] {
        let mut bindings = canonical.clone();
        bindings.inputs.insert(field.into(), invalid);
        assert!(Action::catalog(ACTION, 1, bindings).is_err());
    }
    let mut bindings = canonical.clone();
    bindings
        .inputs
        .insert("encoding".into(), Input::Text("utf-8".into()));
    assert!(Action::catalog(ACTION, 1, bindings).is_err());
    let mut bindings = canonical;
    bindings
        .outputs
        .insert("unexpected".into(), id("path_local"));
    assert!(Action::catalog(ACTION, 1, bindings).is_err());

    // Exact alias refuses at action construction; other wrong references
    // must pass shape construction and fail document admission.
    assert!(matches!(
        Action::catalog(ACTION, 1, exact(Input::Variable(id("path_in")), "path_in")),
        Err(EditError::InvalidBinding)
    ));
    let mut denied = vec![
        (
            exact(Input::Variable(id("path_local")), "path_out"),
            EditError::InvalidScope,
        ),
        (
            exact(Input::Variable(id("text_in")), "path_out"),
            EditError::InvalidBinding,
        ),
        (
            exact(Input::Variable(id("retired")), "path_out"),
            EditError::InvalidScope,
        ),
        (exact(selected_path(), "path_in"), EditError::InvalidScope),
        (
            exact(selected_path(), "text_out"),
            EditError::InvalidBinding,
        ),
        (exact(selected_path(), "retired"), EditError::InvalidScope),
    ];
    for (table, cause) in [
        ("rows_local", EditError::InvalidScope),
        ("text_in", EditError::InvalidBinding),
        ("retired", EditError::InvalidScope),
    ] {
        let mut bindings = exact(selected_path(), "path_out");
        bindings
            .inputs
            .insert("table".into(), Input::Variable(id(table)));
        denied.push((bindings, cause));
    }
    for (bindings, cause) in denied {
        let action = Action::catalog(ACTION, 1, bindings).expect("references pass shape only");
        assert_eq!(draft.dispatch(insert(action, 7)), Err(cause));
        assert_unmodified(&draft, &before);
    }

    let action = Action::catalog(ACTION, 1, exact(selected_path(), "path_out")).unwrap();
    assert_eq!(
        draft.dispatch(insert(action, 6)),
        Err(EditError::StaleRevision {
            expected: 6,
            actual: 7
        })
    );
    assert_unmodified(&draft, &before);
    let prospective = "prospective_destination";
    let action = Action::catalog(ACTION, 1, exact(selected_path(), prospective)).unwrap();
    assert_eq!(
        draft.dispatch(Command::InsertActionWithLocal {
            slot: slot(7),
            node_id: id("export_step"),
            action,
            variable: Variable {
                id: id(prospective),
                name: "Prospective".into(),
                ty: Scalar::FilePath,
                scope: Scope::Local,
            },
        }),
        Err(EditError::InvalidBinding)
    );
    assert_unmodified(&draft, &before);

    // Saved repair is Path-only; even reapplying the canonical collision
    // policy is unsupported. A Path may not alias its output or use a Local.
    let action = Action::catalog(ACTION, 1, exact(selected_path(), "path_out")).unwrap();
    draft.dispatch(insert(action, 7)).unwrap();
    let inserted = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    for (key, value, expected) in [
        (
            "collision",
            Input::Text("fail".into()),
            Err(EditError::InvalidBinding),
        ),
        (
            "path",
            Input::Variable(id("path_out")),
            Err(EditError::InvalidBinding),
        ),
        (
            "path",
            Input::Variable(id("path_local")),
            Err(EditError::InvalidScope),
        ),
        // Reapplying the exact opaque Path succeeds without a new edit.
        ("path", selected_path(), Ok(())),
    ] {
        let edit = Command::SetBinding {
            workflow: id("csv_write_authoring_witness"),
            revision: 8,
            node_id: id("export_step"),
            binding: Binding::Field {
                action: ACTION.into(),
                version: 1,
                change: Change::Input {
                    key: key.into(),
                    value: Some(value),
                },
            },
        };
        assert_eq!(draft.dispatch(edit), expected);
        assert_eq!(draft.to_bytes().unwrap(), inserted);
        assert_eq!(draft.editor().document().revision(), 8);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 1);
    }
}

#[test]
fn csv_write_import_retains_unapproved_but_structural_delimiter_bytes_read_only() {
    let mut draft = draft();
    let action = Action::catalog(ACTION, 1, exact(selected_path(), "path_out")).unwrap();
    draft.dispatch(insert(action, 7)).unwrap();
    let mut wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    wire["body"][0]["inputs"]["delimiter"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    let bytes = serde_json::to_vec_pretty(&wire).unwrap();
    let Ok(OpenedWorkflow::ReadOnly(opened)) = decode(&bytes) else {
        panic!("never silently drop unapproved data or promote it into an editable action");
    };
    assert!(matches!(
        opened.reason(),
        ReadOnlyReason::UnsupportedV1("action fields")
    ));
    assert_eq!(opened.original_bytes(), bytes.as_slice());
}

#[test]
fn csv_write_checks_existing_encoder_before_publishing_the_exact_wire_boundary() {
    let candidate = || Action::catalog(ACTION, 1, exact(selected_path(), "path_out")).unwrap();
    let mut inserted = draft();
    inserted.dispatch(insert(candidate(), 7)).unwrap();
    // The encoder falls back from pretty output (and its trailing LF) to
    // compact JSON at the limit. Measure that exact compact representation.
    let inserted_wire: Value = serde_json::from_slice(&inserted.to_bytes().unwrap()).unwrap();
    let remaining = MAX_WORKFLOW_BYTES - serde_json::to_vec(&inserted_wire).unwrap().len();
    let blank = |padding| {
        let mut wire: Value = serde_json::from_slice(&draft().to_bytes().unwrap()).unwrap();
        let name = wire["name"].as_str().unwrap().to_owned() + &"X".repeat(padding);
        wire["name"] = json!(name);
        let bytes = serde_json::to_vec(&wire).unwrap();
        let Ok(OpenedWorkflow::Editable(draft)) = decode(&bytes) else {
            panic!("initial blank draft is under capacity");
        };
        draft
    };

    let mut at_limit = blank(remaining);
    at_limit.dispatch(insert(candidate(), 7)).unwrap();
    let at_limit_bytes = at_limit.to_bytes().unwrap();
    assert_eq!(at_limit_bytes.len(), MAX_WORKFLOW_BYTES);
    assert_eq!(at_limit.editor().undo_depth(), 1);
    assert!(matches!(
        decode(&at_limit_bytes),
        Ok(OpenedWorkflow::Editable(_))
    ));

    let mut over_limit = blank(remaining + 1);
    let before = over_limit.to_bytes().unwrap();
    assert!(before.len() < MAX_WORKFLOW_BYTES);
    assert!(matches!(
        over_limit.dispatch_with_diagnostic(insert(candidate(), 7)),
        Err(DraftEditError::WireTooLarge)
    ));
    assert_unmodified(&over_limit, &before);
}

#[test]
fn csv_write_saved_path_rebind_uses_exact_scoped_draft_only() {
    use lensweft_editor::{Binding, Change};

    let mut project = draft();
    project
        .dispatch(insert(
            Action::catalog(ACTION, 1, exact(selected_path(), "path_out")).unwrap(),
            7,
        ))
        .unwrap();
    let baseline = project.to_bytes().unwrap();
    let checkpoint = project.editor().history_state();
    let source = Input::Variable(id("path_in"));
    let edit = |revision, binding| Command::SetBinding {
        workflow: id("csv_write_authoring_witness"),
        revision,
        node_id: id("export_step"),
        binding,
    };
    let field = |change| Binding::Field {
        action: ACTION.into(),
        version: 1,
        change,
    };
    let path = |value| {
        field(Change::Input {
            key: "path".into(),
            value: Some(value),
        })
    };
    for change in [
        field(Change::Input {
            key: "delimiter".into(),
            value: Some(Input::Text(", ".into())),
        }),
        field(Change::Input {
            key: "collision".into(),
            value: Some(Input::Text("fail".into())),
        }),
        field(Change::Input {
            key: "table".into(),
            value: Some(Input::Variable(id("rows_local"))),
        }),
        field(Change::Output {
            key: "file".into(),
            value: Some(id("path_local")),
        }),
        path(Input::Variable(id("path_local"))),
        path(Input::Variable(id("path_out"))),
        path(Input::FilePath(" \t ".into())),
    ] {
        assert!(project.dispatch(edit(8, change)).is_err());
        assert_eq!(project.to_bytes().unwrap(), baseline);
        assert_eq!(project.editor().history_state(), checkpoint);
    }
    assert!(project.dispatch(edit(7, path(source.clone()))).is_err());
    let mut raw = EditorSession::new(project.editor().document().clone());
    assert!(raw.dispatch(edit(8, path(source.clone()))).is_err());
    let Action::Catalog(all) =
        Action::catalog(ACTION, 1, exact(source.clone(), "path_out")).unwrap()
    else {
        panic!("canonical CSV Write");
    };
    assert!(project.dispatch(edit(8, Binding::Catalog(all))).is_err());
    assert_eq!(project.to_bytes().unwrap(), baseline);
    assert_eq!(project.editor().history_state(), checkpoint);

    project
        .dispatch(edit(8, path(source)))
        .expect("exact existing path is safe to edit");
    let bytes = project.to_bytes().unwrap();
    let mut expected: Value = serde_json::from_slice(&baseline).unwrap();
    expected["revision"] = json!(9);
    expected["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"path_in"});
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    assert_eq!(project.editor().undo_depth(), 2);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("exact edited workflow reopens without effects");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    project.dispatch(Command::Undo).unwrap();
    assert_eq!(project.editor().history_state(), checkpoint);
    assert_eq!(project.editor().undo_depth(), 1);
    let mut restored: Value = serde_json::from_slice(&project.to_bytes().unwrap()).unwrap();
    assert_eq!(restored["revision"], 10);
    restored["revision"] = json!(8);
    assert_eq!(
        restored,
        serde_json::from_slice::<Value>(&baseline).unwrap()
    );
}

#[test]
fn csv_write_saved_path_at_capacity_is_refused_before_publication() {
    use lensweft_editor::{Binding, Change};

    let mut d = draft();
    d.dispatch(insert(
        Action::catalog(ACTION, 1, exact(selected_path(), "path_out")).unwrap(),
        7,
    ))
    .unwrap();
    let mut at_limit: Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
    let no_padding = serde_json::to_vec(&at_limit).unwrap().len();
    let prefix = at_limit["name"].as_str().unwrap().to_owned();
    at_limit["name"] = json!(prefix + &"X".repeat(MAX_WORKFLOW_BYTES - no_padding));
    let original = serde_json::to_vec(&at_limit).unwrap();
    assert_eq!(original.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut d) = decode(&original).unwrap() else {
        panic!("exact capacity CSV draft");
    };
    let edit = Command::SetBinding {
        workflow: id("csv_write_authoring_witness"),
        revision: 8,
        node_id: id("export_step"),
        binding: Binding::Field {
            action: ACTION.into(),
            version: 1,
            change: Change::Input {
                key: "path".into(),
                value: Some(Input::FilePath(format!(
                    "{}x",
                    match selected_path() {
                        Input::FilePath(path) => path,
                        _ => unreachable!(),
                    }
                ))),
            },
        },
    };
    assert_eq!(
        d.dispatch_with_diagnostic(edit),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(d.to_bytes().unwrap(), original);
    assert_eq!(d.editor().document().revision(), 8);
    assert!(!d.editor().can_undo());
}

fn saved_table_draft() -> WorkflowDraft {
    let source = draft();
    let template = source.editor().document();
    let mut variables = template.variables().to_vec();
    variables.extend([
        Variable {
            id: id("rows_distinct_input"),
            name: "Duplicate display name".into(),
            ty: Scalar::DataTable,
            scope: Scope::Input,
        },
        Variable {
            id: id("rows_wrong_output"),
            name: "Duplicate display name".into(),
            ty: Scalar::DataTable,
            scope: Scope::Output,
        },
    ]);
    let mut project = WorkflowDraft::new(
        "Synthetic CSV Write",
        EditorSession::new(
            WorkflowDocument::with_variables(
                template.id().clone(),
                template.revision(),
                vec![],
                variables,
            )
            .unwrap(),
        ),
    );
    project
        .dispatch(insert(
            Action::catalog(ACTION, 1, exact(selected_path(), "path_out")).unwrap(),
            7,
        ))
        .unwrap();
    project
}

fn saved_table_command(revision: u64, value: Option<Input>) -> Command {
    use lensweft_editor::{Binding, Change};

    Command::SetBinding {
        workflow: id("csv_write_authoring_witness"),
        revision,
        node_id: id("export_step"),
        binding: Binding::Field {
            action: ACTION.into(),
            version: 1,
            change: Change::Input {
                key: "table".into(),
                value,
            },
        },
    }
}

#[test]
fn csv_write_saved_table_changes_only_a_declared_workflow_input() {
    let mut project = saved_table_draft();
    let baseline = project.to_bytes().unwrap();
    let checkpoint = project.editor().history_state();
    let correct = || Some(Input::Variable(id("rows_distinct_input")));
    for refused in [
        saved_table_command(7, correct()),
        saved_table_command(8, None),
        saved_table_command(8, Some(Input::Text("rows_distinct_input".into()))),
        saved_table_command(8, Some(Input::Variable(id("rows_local")))),
        saved_table_command(8, Some(Input::Variable(id("rows_wrong_output")))),
        saved_table_command(8, Some(Input::Variable(id("text_in")))),
        saved_table_command(8, Some(Input::Variable(id("deleted_rows")))),
    ] {
        assert!(project.dispatch(refused).is_err());
        assert_eq!(project.to_bytes().unwrap(), baseline);
        assert_eq!(project.editor().history_state(), checkpoint);
    }
    let mut raw = EditorSession::new(project.editor().document().clone());
    assert!(raw.dispatch(saved_table_command(8, correct())).is_err());
    project
        .dispatch(saved_table_command(8, correct()))
        .expect("saved CSV Write accepts only a declared DataTable Workflow Input");

    let bytes = project.to_bytes().unwrap();
    let mut expected: Value = serde_json::from_slice(&baseline).unwrap();
    expected["revision"] = json!(9);
    expected["body"][0]["inputs"]["table"] = json!({"kind":"variable","id":"rows_distinct_input"});
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    assert_eq!(project.editor().undo_depth(), 2);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("edited v1 remains authorable without external effects");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    let edited = project.editor().history_state();
    project.dispatch(saved_table_command(9, correct())).unwrap();
    assert_eq!(project.to_bytes().unwrap(), bytes);
    assert_eq!(project.editor().history_state(), edited);

    project.dispatch(Command::Undo).unwrap();
    assert_eq!(project.editor().history_state(), checkpoint);
    assert_eq!(project.editor().undo_depth(), 1);
    let mut restored: Value = serde_json::from_slice(&project.to_bytes().unwrap()).unwrap();
    assert_eq!(restored["revision"], 10);
    restored["revision"] = json!(8);
    assert_eq!(
        restored,
        serde_json::from_slice::<Value>(&baseline).unwrap()
    );
}

#[test]
fn csv_write_saved_table_preflights_the_complete_workflow_before_publication() {
    let mut wire: Value = serde_json::from_slice(&saved_table_draft().to_bytes().unwrap()).unwrap();
    let compact = serde_json::to_vec(&wire).unwrap().len();
    let name =
        wire["name"].as_str().unwrap().to_owned() + &"X".repeat(MAX_WORKFLOW_BYTES - compact);
    wire["name"] = json!(name);
    let original = serde_json::to_vec(&wire).unwrap();
    assert_eq!(original.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut project) = decode(&original).unwrap() else {
        panic!("exact-capacity CSV seed remains editable");
    };
    assert_eq!(project.to_bytes().unwrap(), original);
    let checkpoint = project.editor().history_state();
    assert_eq!(
        project.dispatch_with_diagnostic(saved_table_command(
            8,
            Some(Input::Variable(id("rows_distinct_input"))),
        )),
        Err(DraftEditError::WireTooLarge),
    );
    assert_eq!(project.to_bytes().unwrap(), original);
    assert_eq!(project.editor().document().revision(), 8);
    assert_eq!(project.editor().history_state(), checkpoint);
    assert!(!project.editor().can_undo());
}
