//! Narrow R3 authoring wire and real Editor transactions; no extraction or I/O.

use lensweft_editor::{
    workflow::{
        decode, JsonError, JsonLiteral, OpenedWorkflow, ReadOnlyReason, WorkflowDraft,
        WorkflowError, MAX_JSON_DEPTH, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Command, EditError, EditorSession, Id, Input, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};

const ACTION: &str = "data.extract_json";
const PATH: &str = "  opaque $[a] · путь  ";
const PAYLOAD: &str = r#"{"n":9007199254740993123456789,"d":9007199254740993.0100,"z":null,"a":[{"label":"🧭"},false]}"#;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn bindings(source: Input, path: Input, destination: &str) -> Bindings {
    Bindings {
        inputs: [("value".into(), source), ("path".into(), path)].into(),
        outputs: [("value".into(), id(destination))].into(),
    }
}

fn action(payload: &str, path: &str, destination: &str) -> Action {
    Action::catalog(
        ACTION,
        1,
        bindings(
            Input::Json(JsonLiteral::parse(payload).unwrap()),
            Input::Text(path.into()),
            destination,
        ),
    )
    .unwrap()
}

fn draft(action: Action) -> WorkflowDraft {
    let vars = [
        ("local", Scope::Local, Scalar::Json),
        ("out", Scope::Output, Scalar::Json),
        ("wrong", Scope::Output, Scalar::Record),
        ("source", Scope::Input, Scalar::Text),
    ]
    .map(|(key, scope, ty)| Variable {
        id: id(key),
        name: "Same label".into(),
        scope,
        ty,
    });
    let body = vec![Node::Action {
        id: id("step"),
        action,
    }];
    WorkflowDraft::new(
        "Extract JSON authoring",
        EditorSession::new(
            WorkflowDocument::with_variables(id("flow"), 7, body, vars.into()).unwrap(),
        ),
    )
}

fn replace(action: Action, revision: u64) -> Command {
    let Action::Catalog(node) = action else {
        panic!("expected Extract JSON")
    };
    Command::SetBinding {
        workflow: id("flow"),
        revision,
        node_id: id("step"),
        binding: Binding::Catalog(node),
    }
}

#[test]
fn extract_json_v1_literal_keeps_directions_path_and_precise_values_on_roundtrip() {
    let selected = action(PAYLOAD, PATH, "out");
    let draft = draft(selected.clone());
    let bytes = draft.to_bytes().unwrap();
    let wire_text = std::str::from_utf8(&bytes).unwrap();
    assert!(wire_text.contains("9007199254740993123456789"));
    assert!(wire_text.contains("9007199254740993.0100"));
    let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let step = &wire["body"][0];
    assert_eq!(step["inputs"]["value"]["kind"], "literal");
    assert_eq!(step["inputs"]["value"]["value"]["type"], "JSON");
    assert_eq!(
        step["inputs"]["value"]["value"]["value"].get("z"),
        Some(&serde_json::Value::Null)
    );
    assert_eq!(step["inputs"]["path"]["value"]["value"], PATH);
    assert_eq!(step["outputs"]["value"], "out");
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("expected editable Extract JSON")
    };
    assert_eq!(
        reopened.editor().document().body(),
        draft.editor().document().body()
    );
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
}

#[test]
fn extract_json_v1_rejects_other_modes_wrong_types_roles_and_versions() {
    let json = || Input::Json(JsonLiteral::parse(PAYLOAD).unwrap());
    let path = || Input::Text(PATH.into());
    for candidate in [
        bindings(Input::Text(PAYLOAD.into()), path(), "out"),
        bindings(Input::Variable(id("source")), path(), "out"),
        bindings(json(), Input::Variable(id("source")), "out"),
        bindings(json(), Input::FilePath(PATH.into()), "out"),
    ] {
        assert_eq!(
            Action::catalog(ACTION, 1, candidate),
            Err(EditError::InvalidBinding)
        );
    }
    let mut misplaced = bindings(json(), path(), "out");
    misplaced.outputs.insert("path".into(), id("local"));
    assert_eq!(
        Action::catalog(ACTION, 1, misplaced),
        Err(EditError::InvalidBinding)
    );
    let mut missing = bindings(json(), path(), "out");
    missing.inputs.remove("value");
    assert_eq!(
        Action::catalog(ACTION, 1, missing),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        Action::catalog(ACTION, 2, bindings(json(), path(), "out")),
        Err(EditError::InvalidBinding)
    );

    let encoded_json_as_parse_text = Bindings {
        inputs: [("text".into(), json())].into(),
        outputs: [("value".into(), id("out"))].into(),
    };
    assert_eq!(
        Action::catalog("data.parse_json", 1, encoded_json_as_parse_text),
        Err(EditError::InvalidBinding)
    );
    let existing_parse = Bindings {
        inputs: [("text".into(), Input::Text(PAYLOAD.into()))].into(),
        outputs: [("value".into(), id("out"))].into(),
    };
    assert!(Action::catalog("data.parse_json", 1, existing_parse).is_ok());
    // Explicit null is a required typed JSON value, unlike an absent binding.
    assert!(Action::catalog(
        ACTION,
        1,
        bindings(
            Input::Json(JsonLiteral::parse("null").unwrap()),
            path(),
            "out"
        ),
    )
    .is_ok());
}

#[test]
fn extract_json_v1_apply_and_undo_are_atomic_and_revision_fenced() {
    let mut draft = draft(action(
        r#"{"b":null, "a":9007199254740993.0100}"#,
        PATH,
        "local",
    ));
    let initial = draft.to_bytes().unwrap();
    let prior = draft.editor().document().body().to_vec();
    let history = draft.editor().history_state();
    let equal = action(r#"{ "a":9007199254740993.0100, "b":null }"#, PATH, "local");
    draft.dispatch(replace(equal, 7)).unwrap();
    assert_eq!(draft.to_bytes().unwrap(), initial);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);

    for (command, error) in [
        (
            replace(action("false", PATH, "wrong"), 7),
            EditError::InvalidBinding,
        ),
        (
            replace(action("false", PATH, "source"), 7),
            EditError::InvalidScope,
        ),
        (
            replace(action("false", PATH, "out"), 6),
            EditError::StaleRevision {
                expected: 6,
                actual: 7,
            },
        ),
    ] {
        assert_eq!(draft.dispatch(command), Err(error));
        assert_eq!(draft.to_bytes().unwrap(), initial);
        assert_eq!(draft.editor().undo_depth(), 0);
    }

    draft
        .dispatch(replace(action("false", " changed ", "out"), 7))
        .unwrap();
    assert_eq!(draft.editor().document().revision(), 8);
    assert_eq!(draft.editor().undo_depth(), 1);
    let bytes = draft.to_bytes().unwrap();
    let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        wire["body"][0]["inputs"]["path"]["value"]["value"],
        " changed "
    );
    assert_eq!(wire["body"][0]["inputs"]["value"]["value"]["value"], false);
    assert_eq!(wire["body"][0]["outputs"]["value"], "out");
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().revision(), 9);
    assert_eq!(draft.editor().document().body(), prior.as_slice());
    assert_eq!(draft.editor().history_state(), history);
}

#[test]
fn extract_json_v1_refuses_ambiguous_or_unretainable_literal_bytes() {
    const DUPLICATE: &str = r#"{"nested":{"dup":1,"du\u0070":2}}"#;
    assert_eq!(JsonLiteral::parse(DUPLICATE), Err(JsonError::Invalid));
    assert_eq!(
        JsonLiteral::parse(&format!("\"{}\"", "x".repeat(MAX_WORKFLOW_BYTES))),
        Err(JsonError::TooLarge)
    );
    let original = String::from_utf8(
        draft(action("\"sentinel_value\"", PATH, "out"))
            .to_bytes()
            .unwrap(),
    )
    .unwrap();
    let signed_zero = JsonLiteral::parse("-0").unwrap();
    assert_eq!(serde_json::to_string(signed_zero.as_value()).unwrap(), "-0");
    let wire = original.replacen("\"sentinel_value\"", "-0", 1);
    let OpenedWorkflow::Editable(reopened) = decode(wire.as_bytes()).unwrap() else {
        panic!("expected editable Extract JSON with preserved negative zero")
    };
    assert_eq!(reopened.to_bytes().unwrap().as_slice(), wire.as_bytes());

    // This valid JSON number is normalized by the locked serde_json decoder;
    // the authoring boundary must refuse it rather than silently changing it.
    const NORMALIZED_NUMBER: &str = "1E3";
    let normalized: serde_json::Value = serde_json::from_str(NORMALIZED_NUMBER).unwrap();
    assert_eq!(normalized.as_number().unwrap().as_str(), "1e+3");
    assert_eq!(
        JsonLiteral::parse(NORMALIZED_NUMBER),
        Err(JsonError::Invalid)
    );
    let wire = original.replacen("\"sentinel_value\"", DUPLICATE, 1);
    assert!(matches!(
        decode(wire.as_bytes()),
        Err(WorkflowError::Invalid("duplicate JSON object key"))
    ));
    let wire = original.replacen("\"sentinel_value\"", NORMALIZED_NUMBER, 1);
    let OpenedWorkflow::ReadOnly(held) = decode(wire.as_bytes()).unwrap() else {
        panic!("a respelled JSON number must not become editable")
    };
    assert_eq!(
        held.reason(),
        &ReadOnlyReason::UnsupportedV1("number literal spelling")
    );
    assert_eq!(held.original_bytes(), wire.as_bytes());
    for malformed in ["01", "[1,]"] {
        assert_eq!(JsonLiteral::parse(malformed), Err(JsonError::Invalid));
        let wire = original.replacen("\"sentinel_value\"", malformed, 1);
        assert!(matches!(
            decode(wire.as_bytes()),
            Err(WorkflowError::InvalidJson(_))
        ));
    }
}

#[test]
fn extract_json_v1_refuses_enclosing_wire_overflow_before_the_live_edit() {
    let normal = draft(action("null", PATH, "out"));
    let nested = Node::If {
        id: id("branch"),
        condition: true,
        then_body: normal.editor().document().body().to_vec(),
        else_body: Vec::new(),
    };
    let document = WorkflowDocument::with_variables(
        id("flow"),
        7,
        vec![nested],
        normal.editor().document().variables().to_vec(),
    )
    .unwrap();
    let mut direct = EditorSession::new(document.clone());
    let mut draft = WorkflowDraft::new("Nested", EditorSession::new(document));
    let before = draft.to_bytes().unwrap();
    let deep = format!(
        "{}null{}",
        "[".repeat(MAX_JSON_DEPTH - 6),
        "]".repeat(MAX_JSON_DEPTH - 6)
    );
    let large = format!("\"{}\"", "x".repeat(MAX_WORKFLOW_BYTES - 3));
    for payload in [deep, large] {
        let command = replace(action(&payload, PATH, "out"), 7);
        assert_eq!(
            direct.dispatch(command.clone()),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(direct.document().revision(), 7);
        assert_eq!(direct.undo_depth(), 0);
        assert_eq!(draft.dispatch(command), Err(EditError::InvalidBinding));
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    assert_eq!(
        lensweft_catalog::availability(ACTION, Some(1)),
        lensweft_catalog::Availability::Unsupported,
    );
}
