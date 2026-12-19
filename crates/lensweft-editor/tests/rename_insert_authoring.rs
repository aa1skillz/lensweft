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
    rejected(
        &mut draft,
        Command::InsertActionWithLocal {
            slot: slot(REV),
            node_id: id("renamed"),
            action: staged,
            variable: variable("new_path", Scalar::FilePath, Scope::Local),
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
            change: Change::Output {
                key: "file".into(),
                value: Some(id("local_path")),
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
