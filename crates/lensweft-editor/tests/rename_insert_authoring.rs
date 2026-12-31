//! In-memory Rename v2 authoring. No OS or filesystem operations.
use lensweft_catalog::{
    availability, Availability, FILE_RENAME_AUTHORING_VERSION as V2, FILE_RENAME_ID as RENAME,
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

const REV: u64 = 7;
const NAME: &str = "  e\u{301} Đ  ";

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn variable(raw: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(raw),
        name: "Same label".into(),
        ty,
        scope,
    }
}

fn empty() -> WorkflowDraft {
    WorkflowDraft::new(
        "Inert Rename",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("inert_rename"),
                REV,
                vec![],
                vec![
                    variable("source_path", Scalar::FilePath, Scope::Input),
                    variable("local_path", Scalar::FilePath, Scope::Local),
                    variable("out_path", Scalar::FilePath, Scope::Output),
                    variable("source_text", Scalar::Text, Scope::Input),
                    variable("wrong_output", Scalar::Text, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    )
}

fn slot(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("inert_rename"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: slot(revision),
        node_id: id("renamed"),
        action,
    }
}

fn bindings(source: Input, name: &str, output: &str) -> Bindings {
    Bindings {
        inputs: [
            ("source".into(), source),
            ("name".into(), Input::Text(name.into())),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(output))].into(),
    }
}

fn rename() -> Action {
    Action::catalog(
        RENAME,
        V2,
        bindings(Input::FilePath("opaque".into()), NAME, "out_path"),
    )
    .unwrap()
}

fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn editorial_copy(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("valid Rename v2 remains editable");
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
fn rename_insert_preserves_opaque_typed_bytes_and_explicit_fail_with_one_undo() {
    let opaque = "  synthetic: \r\n e\u{301}  ";
    for (source, expected, output) in [
        (
            Input::FilePath(opaque.into()),
            json!({"kind":"literal","value":{"type":"FilePath","value":opaque}}),
            "out_path",
        ),
        (
            Input::Variable(id("source_path")),
            json!({"kind":"variable","id":"source_path"}),
            "local_path",
        ),
    ] {
        let mut draft = empty();
        let original = wire(&draft);
        let action = Action::catalog(RENAME, V2, bindings(source, NAME, output)).unwrap();
        draft.dispatch(insert(action, REV)).unwrap();
        let inserted = wire(&draft);
        assert_eq!(inserted["schema_version"], 1);
        assert_eq!(inserted["variables"], original["variables"]);
        assert_eq!(
            inserted["body"],
            json!([{
                "kind":"action", "id":"renamed", "action":"file.rename", "version":2,
                "inputs":{
                    "source":expected,
                    "name":{"kind":"literal","value":{"type":"Text","value":NAME}},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
                },
                "outputs":{"file":output}
            }])
        );
        let bytes = draft.to_bytes().unwrap();
        assert_eq!(editorial_copy(&bytes).to_bytes().unwrap(), bytes);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        let after = wire(&draft);
        assert_eq!(after["body"], original["body"]);
        assert_eq!(after["variables"], original["variables"]);
    }

    // Limits are decoded UTF-8 bytes, not characters, and are inclusive.
    let edge = bindings(
        Input::FilePath("é".repeat(512)),
        &("é".repeat(127) + "a"),
        "out_path",
    );
    assert!(Action::catalog(RENAME, V2, edge).is_ok());
    assert_eq!(availability(RENAME, Some(V2)), Availability::Unsupported);
}

#[test]
fn rename_insert_refuses_wrong_shape_policy_alias_scope_or_saved_mutation() {
    let valid = bindings(Input::Variable(id("source_path")), NAME, "out_path");
    for value in [
        "",
        "  ",
        ".",
        "..",
        "aa/bb",
        "aa\\bb",
        "a\0b",
        "a\u{009f}b",
        "a\nb",
    ] {
        let mut invalid = valid.clone();
        invalid
            .inputs
            .insert("name".into(), Input::Text(value.into()));
        assert_eq!(
            Action::catalog(RENAME, V2, invalid),
            Err(EditError::InvalidBinding)
        );
    }
    let mut invalids = vec![
        bindings(Input::FilePath("  ".into()), NAME, "out_path"),
        bindings(Input::FilePath("é".repeat(512) + "a"), NAME, "out_path"),
        bindings(Input::Text("not a typed FilePath".into()), NAME, "out_path"),
        bindings(
            Input::Variable(id("source_path")),
            &"é".repeat(128),
            "out_path",
        ),
        bindings(Input::Variable(id("source_path")), NAME, "source_path"),
    ];
    for variant in [
        None,
        Some(Input::Text("FAIL".into())),
        Some(Input::Text("fail_if_exists".into())),
        Some(Input::Text("overwrite".into())),
        Some(Input::Variable(id("source_text"))),
    ] {
        let mut invalid = valid.clone();
        invalid.inputs.remove("collision");
        if let Some(value) = variant {
            invalid.inputs.insert("collision".into(), value);
        }
        invalids.push(invalid);
    }
    let mut variable_name = valid.clone();
    variable_name
        .inputs
        .insert("name".into(), Input::Variable(id("source_text")));
    invalids.push(variable_name);
    let mut unknown_output = valid.clone();
    unknown_output
        .outputs
        .insert("extra".into(), id("local_path"));
    invalids.push(unknown_output);
    for invalid in invalids {
        assert_eq!(
            Action::catalog(RENAME, V2, invalid),
            Err(EditError::InvalidBinding)
        );
    }

    let mut draft = empty();
    for (source, output) in [
        ("local_path", "out_path"),
        ("out_path", "local_path"),
        ("source_text", "out_path"),
        ("not_declared", "out_path"),
        ("source_path", "wrong_output"),
        ("source_path", "not_declared"),
    ] {
        let action = Action::catalog(
            RENAME,
            V2,
            bindings(Input::Variable(id(source)), NAME, output),
        )
        .unwrap();
        rejected(&mut draft, insert(action, REV));
    }
    rejected(&mut draft, insert(rename(), REV - 1));
    let staged = Action::catalog(
        RENAME,
        V2,
        bindings(Input::Variable(id("source_path")), NAME, "new_path"),
    )
    .unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(REV),
            node_id: id("renamed"),
            action: staged,
            variables: vec![Variable {
                name: "New result".into(),
                ..variable("new_path", Scalar::FilePath, Scope::Local)
            }],
        },
    );
    draft.dispatch(insert(rename(), REV)).unwrap();
    let Action::Catalog(replacement) = Action::catalog(
        RENAME,
        V2,
        bindings(
            Input::Variable(id("source_path")),
            "replacement",
            "local_path",
        ),
    )
    .unwrap() else {
        unreachable!()
    };
    for binding in [
        Binding::Catalog(replacement),
        Binding::Field {
            action: RENAME.into(),
            version: V2,
            change: Change::Input {
                key: "collision".into(),
                value: Some(Input::Text("replace".into())),
            },
        },
    ] {
        rejected(
            &mut draft,
            Command::SetBinding {
                workflow: id("inert_rename"),
                revision: REV + 1,
                node_id: id("renamed"),
                binding,
            },
        );
    }
}

#[test]
fn rename_raw_v1_v3_and_malformed_v2_are_not_reinterpreted() {
    let mut draft = empty();
    draft.dispatch(insert(rename(), REV)).unwrap();
    let mut edited = wire(&draft);
    let unsupported = |edited: &Value, reason: ReadOnlyReason| {
        let mut bytes = serde_json::to_vec_pretty(edited).unwrap();
        bytes.push(b'\n');
        let OpenedWorkflow::ReadOnly(old) = decode(&bytes).unwrap() else {
            panic!("unsupported Rename input must preserve bytes");
        };
        assert_eq!(old.reason(), &reason);
        assert_eq!(old.original_bytes(), bytes);
    };
    edited["body"][0]["version"] = json!(1);
    unsupported(&edited, ReadOnlyReason::UnsupportedV1("action fields"));
    edited["body"][0]["version"] = json!(3);
    unsupported(
        &edited,
        ReadOnlyReason::UnsupportedV1("action ID or version"),
    );
    edited["body"][0]["version"] = json!(2);
    edited["body"][0]["inputs"]["collision"]["value"]["value"] = json!("FAIL");
    unsupported(&edited, ReadOnlyReason::UnsupportedV1("action fields"));
}

#[test]
fn rename_insert_wire_limit_uses_the_real_encoder_before_mutation() {
    let mut fresh = empty();
    fresh.dispatch(insert(rename(), REV)).unwrap();
    let output = serde_json::to_vec(&wire(&fresh)).unwrap();
    let padding = MAX_WORKFLOW_BYTES - output.len();
    let padded = |size| {
        let mut raw = wire(&empty());
        raw["name"] = json!(raw["name"].as_str().unwrap().to_owned() + &"X".repeat(size));
        editorial_copy(&serde_json::to_vec(&raw).unwrap())
    };
    let mut fitting = padded(padding);
    fitting
        .dispatch_with_diagnostic(insert(rename(), REV))
        .unwrap();
    assert_eq!(fitting.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
    assert_eq!(fitting.editor().undo_depth(), 1);

    let mut too_large = padded(padding + 1);
    assert_eq!(
        rejected(&mut too_large, insert(rename(), REV)),
        DraftEditError::WireTooLarge
    );
}

fn saved_rename_field(version: u32, revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("inert_rename"),
        revision,
        node_id: id("renamed"),
        binding: Binding::Field {
            action: RENAME.into(),
            version,
            change,
        },
    }
}

#[test]
fn rename_v2_saved_directed_source_basename_output_and_noop_reopen() {
    let mut draft = empty();
    draft.dispatch(insert(rename(), REV)).unwrap();
    let prior = wire(&draft);
    let mut expected = prior.clone();
    let raw = "  synthetic: /e\u{301}\t\n  ";
    let next_name = "  name:Đo\u{301}t  ";
    for (i, (change, key, expected_value)) in [
        (
            Change::Input {
                key: "source".into(),
                value: Some(Input::Variable(id("source_path"))),
            },
            "source",
            json!({"kind":"variable","id":"source_path"}),
        ),
        (
            Change::Input {
                key: "source".into(),
                value: Some(Input::FilePath(raw.into())),
            },
            "source",
            json!({"kind":"literal","value":{"type":"FilePath","value":raw}}),
        ),
        (
            Change::Input {
                key: "name".into(),
                value: Some(Input::Text(next_name.into())),
            },
            "name",
            json!({"kind":"literal","value":{"type":"Text","value":next_name}}),
        ),
        (
            Change::Output {
                key: "file".into(),
                value: Some(id("local_path")),
            },
            "file",
            json!("local_path"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let current = REV + 1 + u64::try_from(i).unwrap();
        let history = draft.editor().history_state();
        draft
            .dispatch_with_diagnostic(saved_rename_field(V2, current, change.clone()))
            .unwrap();
        assert_ne!(draft.editor().history_state(), history);
        expected["revision"] = json!(current + 1);
        if key == "file" {
            expected["body"][0]["outputs"]["file"] = expected_value;
        } else {
            expected["body"][0]["inputs"][key] = expected_value;
        }
        assert_eq!(wire(&draft), expected);
        let bytes = draft.to_bytes().unwrap();
        assert_eq!(editorial_copy(&bytes).to_bytes().unwrap(), bytes);
        let history = draft.editor().history_state();
        let depth = draft.editor().undo_depth();
        assert_eq!(depth, i + 2);
        draft
            .dispatch_with_diagnostic(saved_rename_field(V2, current + 1, change))
            .unwrap();
        assert_eq!(draft.to_bytes().unwrap(), bytes);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), depth);
    }
    for _ in 0..4 {
        draft.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(wire(&draft)["body"], prior["body"]);
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_eq!(availability(RENAME, Some(V2)), Availability::Unsupported);
}

#[test]
fn rename_v2_saved_refuses_wrong_version_scope_role_policy_and_bare_edits() {
    let mut draft = empty();
    draft.dispatch(insert(rename(), REV)).unwrap();
    let exact_name = Change::Input {
        key: "name".into(),
        value: Some(Input::Text("replacement".into())),
    };
    // Ensure the persisted route is present before checking its negative cases.
    draft
        .dispatch_with_diagnostic(saved_rename_field(V2, REV + 1, exact_name.clone()))
        .unwrap();
    for change in [
        Change::Input {
            key: "source".into(),
            value: Some(Input::Variable(id("local_path"))),
        },
        Change::Input {
            key: "source".into(),
            value: Some(Input::Variable(id("source_text"))),
        },
        Change::Input {
            key: "source".into(),
            value: Some(Input::FilePath("é".repeat(513))),
        },
        Change::Input {
            key: "name".into(),
            value: Some(Input::Variable(id("source_text"))),
        },
        Change::Input {
            key: "name".into(),
            value: Some(Input::Text("../x".into())),
        },
        Change::Input {
            key: "name".into(),
            value: Some(Input::Text("a\u{0085}b".into())),
        },
        Change::Input {
            key: "name".into(),
            value: None,
        },
        Change::Input {
            key: "collision".into(),
            value: Some(Input::Text("fail".into())),
        },
        Change::Output {
            key: "source".into(),
            value: Some(id("local_path")),
        },
        Change::Output {
            key: "file".into(),
            value: Some(id("source_path")),
        },
        Change::Output {
            key: "file".into(),
            value: Some(id("wrong_output")),
        },
        Change::Output {
            key: "file".into(),
            value: Some(id("retired")),
        },
    ] {
        rejected(&mut draft, saved_rename_field(V2, REV + 2, change));
    }
    for (version, revision) in [(1, REV + 2), (3, REV + 2), (V2, REV + 1)] {
        rejected(
            &mut draft,
            saved_rename_field(version, revision, exact_name.clone()),
        );
    }
    let mut bare = EditorSession::new(draft.editor().document().clone());
    assert!(bare
        .dispatch(saved_rename_field(V2, REV + 2, exact_name))
        .is_err());
    assert_eq!(bare.document().revision(), REV + 2);
    assert_eq!(bare.undo_depth(), 0);
}

#[test]
fn rename_v2_saved_growth_uses_existing_wire_guard_before_undo_or_revision() {
    let mut seed = empty();
    seed.dispatch(insert(rename(), REV)).unwrap();
    let mut raw = wire(&seed);
    let length = serde_json::to_vec(&raw).unwrap().len();
    raw["name"] =
        json!(raw["name"].as_str().unwrap().to_owned() + &"X".repeat(MAX_WORKFLOW_BYTES - length));
    let compact = serde_json::to_vec(&raw).unwrap();
    assert_eq!(compact.len(), MAX_WORKFLOW_BYTES);
    let mut draft = editorial_copy(&compact);
    assert_eq!(draft.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
    assert_eq!(
        rejected(
            &mut draft,
            saved_rename_field(
                V2,
                REV + 1,
                Change::Input {
                    key: "name".into(),
                    value: Some(Input::Text(format!("{NAME}x"))),
                }
            )
        ),
        DraftEditError::WireTooLarge
    );
    assert_eq!(draft.editor().undo_depth(), 0);
}
