//! Literal-only R3 v1 Wait authoring. No clock, sleep, units or runtime dispatch.

use lensweft_editor::{
    workflow::{
        decode, DraftEditError, DurationLiteral, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Node, Scalar, Scope, Variable, WorkflowDocument,
};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn binding(input: Input) -> Bindings {
    Bindings {
        inputs: [("duration".into(), input)].into(),
        outputs: Default::default(),
    }
}

fn wait(raw: &str) -> Action {
    Action::catalog(
        "system.wait",
        1,
        binding(Input::Duration(DurationLiteral::from_wire(raw).unwrap())),
    )
    .unwrap()
}

fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Inert Wait",
        EditorSession::new(WorkflowDocument::new(id("flow"), 7, vec![]).unwrap()),
    )
}

fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: 7,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: slot(),
        node_id: id("wait"),
        action,
    }
}

fn edit(input: Input) -> Command {
    Command::SetBinding {
        workflow: id("flow"),
        revision: 8,
        node_id: id("wait"),
        binding: Binding::Field {
            action: "system.wait".into(),
            version: 1,
            change: Change::Input {
                key: "duration".into(),
                value: Some(input),
            },
        },
    }
}

fn imported(action: &str, version: u32, key: &str, input: &str) -> String {
    format!(
        r#"{{"schema_version":1,"workflow_id":"flow","name":"Inert Wait","revision":7,
        "variables":[],"resources":[],"subflows":[],"layout":{{"positions":{{}}}},
        "body":[{{"kind":"action","id":"wait","action":"{action}","version":{version},
        "inputs":{{"{key}":{input}}},"outputs":{{}}}}]}}"#
    )
}

fn literal(raw: &str) -> String {
    format!(r#"{{"kind":"literal","value":{{"type":"Duration","value":{raw}}}}}"#)
}

#[test]
fn wait_uses_exact_r3_descriptor_and_never_admits_another_direction_or_mode() {
    use lensweft_catalog::{
        availability, resolve, Availability, Choices, Effect, FieldType, Kind, Role,
    };
    let row = resolve("system.wait", Some(1)).unwrap();
    assert_eq!(
        (row.id, row.group.id, row.subgroup, row.icon),
        ("system.wait", "system", "system", "clock")
    );
    let Kind::Action(desc) = &row.kind else {
        panic!("expected an Action");
    };
    let [duration] = desc.fields else {
        panic!("exactly one Wait field");
    };
    assert_eq!(duration.role, Role::Input);
    assert_eq!(duration.key, "duration");
    assert_eq!(duration.ty, FieldType::Duration);
    assert!(duration.required && duration.choices == Choices::Unspecified);
    assert_eq!(desc.effect, Effect::Pure);
    assert!(desc.capabilities.is_empty());
    assert_eq!(
        availability("system.wait", Some(1)),
        Availability::Unsupported
    );

    let input = || Input::Duration(DurationLiteral::from_wire("1").unwrap());
    assert_eq!(
        Action::catalog("system.wait", 1, Bindings::default()),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        Action::catalog("system.wait", 2, binding(input())),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        Action::catalog("system.wait", 1, binding(Input::Text("1".into()))),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        Action::catalog("system.wait", 1, binding(Input::Variable(id("declared")))),
        Err(EditError::InvalidBinding)
    );
    let mut extra = binding(input());
    extra.outputs.insert("duration".into(), id("declared"));
    assert_eq!(
        Action::catalog("system.wait", 1, extra),
        Err(EditError::InvalidBinding)
    );
    let mut wrong_field = Bindings::default();
    wrong_field.inputs.insert("message".into(), input());
    assert_eq!(
        Action::catalog("system.log", 1, wrong_field),
        Err(EditError::InvalidBinding)
    );
    let mut d = draft();
    let prior = d.to_bytes().unwrap();
    assert_eq!(
        d.dispatch(Command::InsertActionWithLocals {
            slot: slot(),
            node_id: id("wait"),
            action: wait("1"),
            variables: vec![Variable {
                id: id("unused"),
                name: "Unused".into(),
                ty: Scalar::Text,
                scope: Scope::Local,
            }],
        }),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(d.to_bytes().unwrap(), prior);
    assert_eq!(d.editor().undo_depth(), 0);
}

#[test]
fn wait_duration_reopens_zero_and_exact_wide_integers_and_undoes_once() {
    for raw in [
        "0",
        "9007199254740993",
        "18446744073709551616",
        "1234567890123456789012345678901234567890",
    ] {
        let wire = imported("system.wait", 1, "duration", &literal(raw));
        let OpenedWorkflow::Editable(imported) = decode(wire.as_bytes()).unwrap() else {
            panic!("exact Duration v1 must be editable: {raw}");
        };
        let Node::Action {
            action: Action::Catalog(step),
            ..
        } = &imported.editor().document().body()[0]
        else {
            panic!("Wait must remain a Catalog action");
        };
        let Input::Duration(actual) = &step.bindings().inputs["duration"] else {
            panic!("Duration must not become Text or JSON");
        };
        assert_eq!(actual.as_wire(), raw);
        let mut d = draft();
        d.dispatch(insert(wait(raw))).unwrap();
        assert_eq!(d.editor().undo_depth(), 1);
        let saved = d.to_bytes().unwrap();
        let json: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        let payload = &json["body"][0]["inputs"]["duration"]["value"];
        assert_eq!(payload["type"], "Duration");
        assert_eq!(payload["value"].as_number().unwrap().as_str(), raw);
        let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
            panic!("reopen");
        };
        assert_eq!(
            reopened.editor().document().body(),
            d.editor().document().body()
        );
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(d.editor().undo_depth(), 0);
        assert!(d.editor().document().body().is_empty());
    }
}

#[test]
fn wait_duration_refuses_noninteger_payloads_and_unadmitted_wires() {
    for raw in [
        "", "01", "+1", "-0", "-1", " 1", "1 ", "1.0", "1e0", "1.5", "\"1\"", "true", "null",
    ] {
        assert!(DurationLiteral::from_wire(raw).is_none(), "{raw}");
        if !raw.trim().is_empty() && raw == raw.trim() {
            let bytes = imported("system.wait", 1, "duration", &literal(raw));
            assert!(
                !matches!(decode(bytes.as_bytes()), Ok(OpenedWorkflow::Editable(_))),
                "{raw}"
            );
        }
    }
    for (action, version, key, payload) in [
        ("system.wait", 3, "duration", literal("1")),
        ("system.log", 1, "message", literal("1")),
        ("system.wait", 1, "unknown", literal("1")),
        (
            "system.wait",
            1,
            "duration",
            r#"{"kind":"variable","id":"declared"}"#.into(),
        ),
        (
            "system.wait",
            1,
            "duration",
            r#"{"kind":"expression","expression":"1"}"#.into(),
        ),
        (
            "system.wait",
            1,
            "duration",
            r#"{"kind":"resource","id":"synthetic"}"#.into(),
        ),
        (
            "system.wait",
            1,
            "duration",
            r#"{"kind":"literal","value":{"type":"Text","value":"1"}}"#.into(),
        ),
        (
            "system.wait",
            1,
            "duration",
            r#"{"kind":"literal","value":{"type":"Duration","value":1,"value":2}}"#.into(),
        ),
    ] {
        let wire = imported(action, version, key, &payload);
        assert!(
            !matches!(decode(wire.as_bytes()), Ok(OpenedWorkflow::Editable(_))),
            "{wire}"
        );
    }
    let typed_input = imported("system.wait", 1, "duration", &literal("1")).replace(
        "\"variables\":[]", "\"variables\":[{\"id\":\"declared\",\"name\":\"No declaration support\",\"type\":\"Duration\",\"scope\":\"input\"}]",
    );
    assert!(!matches!(
        decode(typed_input.as_bytes()),
        Ok(OpenedWorkflow::Editable(_))
    ));
}

#[test]
fn wait_duration_checks_real_wire_capacity_before_insert_or_saved_edit() {
    let almost = "9".repeat(MAX_WORKFLOW_BYTES - 32);
    let mut d = draft();
    let untouched = d.to_bytes().unwrap();
    assert_eq!(
        d.dispatch_with_diagnostic(insert(wait(&almost))),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(d.editor().document().revision(), 7);
    assert_eq!(d.editor().undo_depth(), 0);
    assert_eq!(d.to_bytes().unwrap(), untouched);

    d.dispatch(insert(wait("0"))).unwrap();
    let untouched = d.to_bytes().unwrap();
    let oversized = Input::Duration(DurationLiteral::from_wire(&almost).unwrap());
    assert_eq!(
        d.dispatch_with_diagnostic(edit(oversized)),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(d.editor().document().revision(), 8);
    assert_eq!(d.editor().undo_depth(), 1);
    assert_eq!(d.to_bytes().unwrap(), untouched);

    let compatible = Input::Duration(DurationLiteral::from_wire("18446744073709551616").unwrap());
    d.dispatch(edit(compatible)).unwrap();
    assert_eq!(d.editor().undo_depth(), 2);
    let OpenedWorkflow::Editable(saved) = decode(&d.to_bytes().unwrap()).unwrap() else {
        panic!("saved Duration binding");
    };
    assert_eq!(
        saved.editor().document().body(),
        d.editor().document().body()
    );
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().undo_depth(), 1);
    assert_eq!(
        d.editor().document().body()[0],
        Node::Action {
            id: id("wait"),
            action: wait("0")
        }
    );
}
