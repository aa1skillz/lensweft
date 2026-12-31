//! One saved output rebind plus its Local declaration is one authoring transaction.
use lensweft_catalog::MonthBoundary;
use lensweft_editor::{
    result_type,
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Bindings, Command, Date, EditorSession, Id, Input, InsertionSlot, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn declaration(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    }
}

const CASES: [(&str, &str, Scalar); 6] = [
    ("text.trim", "text", Scalar::Text),
    ("text.replace", "text", Scalar::Text),
    ("text.sanitize_filename", "name", Scalar::Text),
    ("text.split", "parts", Scalar::List),
    ("date.boundary", "date", Scalar::Date),
    ("data.lookup", "record", Scalar::Record),
];

fn action(profile: &str, key: &str, output: &str) -> Action {
    let text = || Input::Text("  Nội dung  ".into());
    let inputs = match profile {
        "text.trim" | "text.sanitize_filename" => [("text".into(), text())].into(),
        "text.replace" => [
            ("text".into(), text()),
            ("from".into(), Input::Text("a".into())),
            ("to".into(), Input::Text("b".into())),
        ]
        .into(),
        "text.split" => [
            ("text".into(), text()),
            ("delimiter".into(), Input::Text(" ".into())),
        ]
        .into(),
        "date.boundary" => [
            (
                "value".into(),
                Input::Date(Date::from_wire("2024-02-29").unwrap()),
            ),
            (
                "which".into(),
                Input::Text(MonthBoundary::Start.wire().into()),
            ),
        ]
        .into(),
        "data.lookup" => [
            ("table".into(), Input::Variable(id("rows"))),
            ("key".into(), Input::Variable(id("key_input"))),
        ]
        .into(),
        _ => unreachable!(),
    };
    Action::catalog(
        profile,
        1,
        Bindings {
            inputs,
            outputs: [(key.into(), id(output))].into(),
        },
    )
    .unwrap()
}

fn seed(profile: &str, key: &str, ty: Scalar) -> WorkflowDraft {
    WorkflowDraft::new(
        "Synthetic saved local",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                7,
                vec![Node::Action {
                    id: id("saved"),
                    action: action(profile, key, "old_output"),
                }],
                vec![
                    declaration("old_output", ty, Scope::Output),
                    declaration("rows", Scalar::DataTable, Scope::Input),
                    declaration("key_input", Scalar::Record, Scope::Input),
                    declaration("unrelated", Scalar::Text, Scope::Local),
                ],
            )
            .unwrap(),
        ),
    )
}

fn command(profile: &str, version: u32, key: &str, revision: u64, variable: Variable) -> Command {
    Command::SetBindingWithLocal {
        workflow: id("flow"),
        revision,
        node_id: id("saved"),
        action: profile.into(),
        version,
        output: key.into(),
        variable,
    }
}

fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn refusal(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    let error = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
    error
}

#[test]
fn canonical_supported_outputs_create_one_local_and_one_undo_without_changing_inputs() {
    for (profile, field, ty) in CASES {
        assert_eq!(
            action(profile, field, "old_output").new_result_type(field),
            Some(ty)
        );
        for input in ["from", "to", "delimiter", "which", "key"] {
            assert_eq!(result_type(profile, 1, input), None);
        }
        assert_eq!(result_type(profile, 1, field), Some(ty));
        let mut draft = seed(profile, field, ty);
        let before = wire(&draft);
        let original_history = draft.editor().history_state();
        let new = declaration("fresh", ty, Scope::Local);
        draft
            .dispatch(command(profile, 1, field, 7, new.clone()))
            .unwrap();
        let saved = wire(&draft);
        assert_eq!(saved["revision"], 8);
        assert_eq!(saved["body"][0]["inputs"], before["body"][0]["inputs"]);
        assert_eq!(saved["body"][0]["outputs"][field], "fresh");
        assert_eq!(draft.editor().document().variables().last(), Some(&new));
        assert_eq!(
            &draft.editor().document().variables()[..4],
            seed(profile, field, ty).editor().document().variables()
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        let bytes = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(opened) = decode(&bytes).unwrap() else {
            panic!("cold saved Local")
        };
        assert_eq!(opened.to_bytes().unwrap(), bytes);
        // Recreating an ID is not an implicit rebind or a new orphan.
        refusal(&mut draft, command(profile, 1, field, 8, new));
        // Later declarations are reversed before this transaction.
        draft
            .dispatch(Command::AddVariable {
                workflow: id("flow"),
                revision: 8,
                variable: declaration("later", Scalar::Text, Scope::Local),
            })
            .unwrap();
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(
            draft.editor().document().variables().last().unwrap().id,
            id("fresh")
        );
        draft.dispatch(Command::Undo).unwrap();
        let mut restored = before;
        restored["revision"] = json!(11);
        assert_eq!(wire(&draft), restored);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.editor().history_state(), original_history);
    }
}

#[test]
fn incompatible_role_profile_type_scope_revision_or_declaration_refuses_atomically() {
    let mut draft = seed("text.trim", "text", Scalar::Text);
    let good = declaration("fresh", Scalar::Text, Scope::Local);
    for command in [
        command("text.trim", 2, "text", 7, good.clone()),
        command("text.trim", 1, "unknown", 7, good.clone()),
        command("text.replace", 1, "text", 7, good.clone()),
        command("text.trim", 1, "text", 6, good.clone()),
        command(
            "text.trim",
            1,
            "text",
            7,
            declaration("fresh", Scalar::List, Scope::Local),
        ),
        command(
            "text.trim",
            1,
            "text",
            7,
            declaration("fresh", Scalar::Text, Scope::Input),
        ),
        command(
            "text.trim",
            1,
            "text",
            7,
            declaration("fresh", Scalar::Text, Scope::Output),
        ),
        command(
            "text.trim",
            1,
            "text",
            7,
            declaration("old_output", Scalar::Text, Scope::Local),
        ),
        command(
            "text.trim",
            1,
            "text",
            7,
            declaration("flow", Scalar::Text, Scope::Local),
        ),
        command(
            "text.trim",
            1,
            "text",
            7,
            declaration("saved", Scalar::Text, Scope::Local),
        ),
        command(
            "text.trim",
            1,
            "text",
            7,
            Variable {
                name: "UNRELATED".into(),
                ..good.clone()
            },
        ),
        command(
            "text.trim",
            1,
            "text",
            7,
            Variable {
                name: " invalid ".into(),
                ..good.clone()
            },
        ),
        Command::SetBindingWithLocal {
            workflow: id("foreign"),
            revision: 7,
            node_id: id("saved"),
            action: "text.trim".into(),
            version: 1,
            output: "text".into(),
            variable: good.clone(),
        },
    ] {
        refusal(&mut draft, command);
    }
    // The catalog says it for every action, each kind of value once.
    for (profile, version, key, ty) in [
        ("data.parse_json", 1, "value", Some(Scalar::Json)),
        ("csv.read", 1, "table", Some(Scalar::DataTable)),
        ("file.info", 1, "info", Some(Scalar::Record)),
        ("file.copy", 1, "file", Some(Scalar::FilePath)),
        ("file.list", 1, "files", Some(Scalar::List)),
        ("file.mkdir", 1, "folder", Some(Scalar::FolderPath)),
        ("boolean.not", 1, "result", Some(Scalar::Boolean)),
        ("date.components", 1, "month", Some(Scalar::Integer)),
        ("date.add", 1, "date", Some(Scalar::Date)),
        ("date.format", 1, "text", Some(Scalar::Text)),
        ("excel.open", 1, "session", Some(Scalar::ExcelSession)),
        // Its settings decide.
        ("var.set", 2, "value", None),
        // Not a result, and not an action.
        ("date.add", 1, "value", None),
        ("date.add", 9, "date", None),
        ("control.if", 1, "value", None),
    ] {
        assert_eq!(result_type(profile, version, key), ty, "{profile}.{key}");
    }
}

#[test]
fn rebinding_a_producer_cannot_orphan_a_later_prior_produced_reader() {
    let trim = action("text.trim", "text", "old_output");
    let replace = Action::catalog(
        "text.replace",
        1,
        Bindings {
            inputs: [
                ("text".into(), Input::Variable(id("old_output"))),
                ("from".into(), Input::Text("a".into())),
                ("to".into(), Input::Text("b".into())),
            ]
            .into(),
            outputs: [("text".into(), id("final_output"))].into(),
        },
    )
    .unwrap();
    let mut draft = WorkflowDraft::new(
        "flow",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                7,
                vec![
                    Node::Action {
                        id: id("saved"),
                        action: trim,
                    },
                    Node::Action {
                        id: id("reader"),
                        action: replace,
                    },
                ],
                vec![
                    declaration("old_output", Scalar::Text, Scope::Output),
                    declaration("final_output", Scalar::Text, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    );
    refusal(
        &mut draft,
        command(
            "text.trim",
            1,
            "text",
            7,
            declaration("fresh", Scalar::Text, Scope::Local),
        ),
    );
}

#[test]
fn full_persisted_wire_refuses_both_halves_before_revision_or_history() {
    let mut value = wire(&seed("text.trim", "text", Scalar::Text));
    let initial = serde_json::to_vec(&value).unwrap().len();
    let name_size = value["name"].as_str().unwrap().len();
    value["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - initial + name_size));
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let OpenedWorkflow::Editable(mut draft) = decode(&bytes).unwrap() else {
        panic!("full seed")
    };
    assert_eq!(
        refusal(
            &mut draft,
            command(
                "text.trim",
                1,
                "text",
                7,
                declaration("fresh", Scalar::Text, Scope::Local)
            )
        ),
        DraftEditError::WireTooLarge
    );
}

#[test]
fn a_new_step_cannot_take_the_id_of_a_value() {
    let taken = declaration("taken", Scalar::Text, Scope::Local);
    let document = WorkflowDocument::with_variables(id("flow"), 1, vec![], vec![taken]).unwrap();
    let mut draft = WorkflowDraft::new("IDs", EditorSession::new(document));
    let before = draft.to_bytes().unwrap();
    let add = |step: &str| Command::InsertActionWithLocals {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision: 1,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id(step),
        action: action("text.trim", "text", "fresh"),
        variables: vec![declaration("fresh", Scalar::Text, Scope::Local)],
    };
    for step in ["taken", "fresh"] {
        assert!(draft.dispatch(add(step)).is_err(), "{step}");
        assert!(draft.to_bytes().unwrap() == before, "{step}");
        assert_eq!(draft.editor().undo_depth(), 0, "{step}");
    }
    draft.dispatch(add("step")).unwrap();
}
