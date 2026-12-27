use super::*;
use crate::workflow::{decode, open, DurationLiteral, OpenedWorkflow, WorkflowDraft};
use crate::{Action, Branch, BranchStep, Command, EditorSession, InsertionSlot, WorkflowDocument};
use serde_json::{json, Value};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn variable(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    }
}

fn draft() -> WorkflowDraft {
    let vars = vec![
        variable("session_a", Scalar::BrowserSession, Scope::Local),
        variable("session_b", Scalar::BrowserSession, Scope::Local),
        variable("page_text", Scalar::Text, Scope::Output),
        variable("page_table", Scalar::DataTable, Scope::Local),
    ];
    let doc = WorkflowDocument::with_variables(id("fixture"), 0, vec![], vars).unwrap();
    WorkflowDraft::new("Browser fixture", EditorSession::new(doc))
}

fn duration(n: &str) -> Input {
    Input::Duration(DurationLiteral::from_wire(n).unwrap())
}

fn bindings(action: &str, session: &str) -> Bindings {
    let mut b = Bindings::default();
    if action == LAUNCH_ID {
        b.inputs
            .insert("profile".into(), Input::Text("fixture".into()));
        b.inputs.insert("headless".into(), Input::Boolean(true));
        b.outputs.insert("session".into(), id(session));
        return b;
    }
    b.inputs
        .insert("session".into(), Input::Variable(id(session)));
    if matches!(action, WAIT_ID | GET_TEXT_ID | EXTRACT_TABLE_ID) {
        b.inputs
            .insert("target".into(), Input::TargetRef(super::tests::target()));
    }
    match action {
        NAVIGATE_ID => {
            b.inputs.insert(
                "url".into(),
                Input::Text("https://fixture.invalid/orders".into()),
            );
        }
        WAIT_ID => {
            b.inputs.insert("timeout".into(), duration("1000"));
        }
        GET_TEXT_ID => {
            b.outputs.insert("text".into(), id("page_text"));
        }
        EXTRACT_TABLE_ID => {
            b.outputs.insert("table".into(), id("page_table"));
        }
        CLOSE_ID => (),
        _ => unreachable!(),
    }
    b
}

fn gap(d: &WorkflowDraft) -> InsertionSlot {
    let doc = d.editor().document();
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: doc.body().last().map(|n| n.id().clone()),
        right: None,
    }
}

fn insert(slot: InsertionSlot, name: &str, action: &str, b: Bindings) -> Command {
    Command::InsertAction {
        slot,
        node_id: id(name),
        action: Action::catalog(action, VERSION, b).unwrap(),
    }
}

fn append(d: &mut WorkflowDraft, name: &str, action: &str) {
    d.dispatch(insert(gap(d), name, action, bindings(action, "session_a")))
        .unwrap();
}

fn refused(d: &mut WorkflowDraft, cmd: Command) {
    let bytes = d.to_bytes().unwrap();
    let revision = d.editor().document().revision();
    let state = d.editor().history_state();
    let depth = d.editor().undo_depth();
    let redo = d.can_redo();
    assert!(d.dispatch(cmd).is_err());
    assert_eq!(d.to_bytes().unwrap(), bytes);
    assert_eq!(d.editor().document().revision(), revision);
    assert_eq!(d.editor().history_state(), state);
    assert_eq!(d.editor().undo_depth(), depth);
    assert_eq!(d.can_redo(), redo);
}

fn wire(d: &WorkflowDraft) -> Value {
    serde_json::from_slice(&d.to_bytes().unwrap()).unwrap()
}

fn read_only(wire: &Value) {
    let bytes = serde_json::to_vec(wire).unwrap();
    let OpenedWorkflow::ReadOnly(saved) = decode(&bytes).unwrap() else {
        panic!("unexpected editable wire")
    };
    assert_eq!(saved.original_bytes(), bytes);
}

#[test]
fn six_edits_save_open_and_undo_one_at_a_time() {
    let mut d = draft();
    let dir = tempfile::tempdir().unwrap();
    let mut prior = vec![];
    for (index, action) in ACTIONS.into_iter().enumerate() {
        prior.push(wire(&d));
        append(&mut d, &format!("step_{index}"), action);
        assert_eq!(d.editor().undo_depth(), index + 1);
        let path = dir.path().join(format!("step_{index}.json"));
        d.save_as(&path).unwrap();
        let OpenedWorkflow::Editable(reopened) = open(path).unwrap() else {
            panic!("read-only after {action}")
        };
        assert_eq!(reopened.to_bytes().unwrap(), d.to_bytes().unwrap());
    }
    while let Some(mut expected) = prior.pop() {
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(d.editor().undo_depth(), prior.len());
        let actual = wire(&d);
        expected["revision"] = actual["revision"].clone();
        assert_eq!(actual, expected);
    }
}

#[test]
fn launch_wait_exact_durations_and_read_only_malformed_wire() {
    let mut d = draft();
    append(&mut d, "launch", LAUNCH_ID);
    let mut b = bindings(WAIT_ID, "session_a");
    b.inputs.insert("stable_ms".into(), duration("250"));
    b.inputs
        .insert("condition".into(), Input::Text("text_contains".into()));
    b.inputs
        .insert("expected".into(), Input::Text("Invoices".into()));
    d.dispatch(insert(gap(&d), "wait", WAIT_ID, b)).unwrap();
    let bytes = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(mut saved) = decode(&bytes).unwrap() else {
        panic!("wait must reopen")
    };
    assert_eq!(saved.to_bytes().unwrap(), bytes);
    let original = wire(&d);
    let edit = |key: &str, input| Command::SetBinding {
        workflow: id("fixture"),
        revision: d.editor().document().revision(),
        node_id: id("wait"),
        binding: crate::Binding::Field {
            action: WAIT_ID.into(),
            version: VERSION,
            change: crate::Change::Input {
                key: key.into(),
                value: Some(input),
            },
        },
    };
    refused(&mut saved, edit("unexpected", Input::Boolean(true)));
    refused(&mut saved, edit("timeout", duration("100")));
    refused(&mut saved, edit("condition", Input::Text("visible".into())));
    saved.dispatch(edit("timeout", duration("2000"))).unwrap();
    assert_eq!(saved.editor().undo_depth(), 1);
    assert_eq!(
        wire(&saved)["body"][1]["inputs"]["timeout"]["value"]["value"],
        2000
    );
    saved.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&saved)["body"], original["body"]);
    let inputs = &original["body"][1]["inputs"];
    assert_eq!(inputs["timeout"]["value"]["value"], 1000);
    assert_eq!(inputs["stable_ms"]["value"]["value"], 250);
    for (pointer, value) in [
        ("/variables/0/scope", json!("output")),
        ("/body/1/inputs/timeout/value/value", json!(0)),
        ("/body/1/inputs/stable_ms/value/value", json!(1001)),
        ("/body/1/inputs/timeout/value/value", json!(1.5)),
        (
            "/body/1/inputs/target/value/value/origin",
            json!("https://user:pass@fixture.invalid"),
        ),
        (
            "/body/1/inputs/target/value/value/frame",
            json!({"handle":1}),
        ),
    ] {
        let mut bad = original.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        read_only(&bad);
    }
    for path in [
        "/body/1/inputs/target/value/value",
        "/body/1/inputs/target/value/value/locator",
    ] {
        let mut bad = original.clone();
        bad.pointer_mut(path).unwrap()["unknown"] = json!("opaque");
        read_only(&bad);
    }
}

#[test]
fn lifecycle_stale_slot_and_nested_refusals_are_atomic() {
    let mut d = draft();
    let stale = gap(&d);
    let attempt = |d: &WorkflowDraft, action| {
        insert(gap(d), "invalid", action, bindings(action, "session_a"))
    };
    let missing = attempt(&d, NAVIGATE_ID);
    refused(&mut d, missing);
    append(&mut d, "launch", LAUNCH_ID);
    refused(
        &mut d,
        insert(
            stale,
            "stale",
            NAVIGATE_ID,
            bindings(NAVIGATE_ID, "session_a"),
        ),
    );
    let duplicate = attempt(&d, LAUNCH_ID);
    refused(&mut d, duplicate);
    append(&mut d, "close", CLOSE_ID);
    for action in ACTIONS {
        let cmd = attempt(&d, action);
        refused(&mut d, cmd);
    }
    d.dispatch(Command::InsertIf {
        slot: gap(&d),
        node_id: id("branch"),
        condition: true,
    })
    .unwrap();
    let mut nested = gap(&d);
    nested.left = None;
    nested.scope.push(BranchStep {
        parent: id("branch"),
        branch: Branch::Then,
    });
    for action in ACTIONS {
        refused(
            &mut d,
            insert(
                nested.clone(),
                "nested",
                action,
                bindings(action, "session_a"),
            ),
        );
    }
    let mut bad = wire(&d);
    let mut step = bad["body"][1].clone();
    step["id"] = json!("nested");
    step["action"] = json!(NAVIGATE_ID);
    step["inputs"]["url"] =
        json!({"kind":"literal","value":{"type":"Text","value":"https://fixture.invalid"}});
    bad["body"][2]["then"] = json!([step]);
    read_only(&bad);
    // Even a live session cannot authorize an action deeper in the tree.
    let branch = bad["body"][2].clone();
    bad["body"][2]["id"] = json!("outer");
    bad["body"][2]["then"] = json!([]);
    bad["body"][2]["else"] = json!([branch]);
    bad["body"].as_array_mut().unwrap().remove(1);
    read_only(&bad);
}

#[test]
fn only_canonical_local_session_fields() {
    for scope in [Scope::Input, Scope::Output] {
        let v = variable("outside", Scalar::BrowserSession, scope);
        assert!(matches!(
            WorkflowDocument::with_variables(id("fixture"), 0, vec![], vec![v]),
            Err(EditError::InvalidScope)
        ));
    }
    let mut d = draft();
    refused(
        &mut d,
        Command::DeclareWorkflowOutput {
            workflow: id("fixture"),
            revision: 0,
            variable: variable("outside", Scalar::BrowserSession, Scope::Output),
        },
    );
    let local = &d.editor().document().variables()[0];
    for action in ACTIONS {
        let field = fields(action, VERSION)
            .unwrap()
            .iter()
            .find(|f| f.key == "session")
            .unwrap();
        local.validate_reference(field).unwrap();
        let forged = Field {
            key: "session",
            role: if action == LAUNCH_ID {
                Role::Output
            } else {
                Role::VariableInput
            },
            ty: FieldType::BrowserSession,
            required: true,
            choices: Choices::Unspecified,
        };
        assert_eq!(
            local.validate_reference(&forged),
            Err(EditError::InvalidBinding)
        );
    }
}

#[test]
fn reject_secrets_and_invalid_origins_without_rewriting_wire() {
    let mut d = draft();
    append(&mut d, "launch", LAUNCH_ID);
    append(&mut d, "navigate", NAVIGATE_ID);
    for url in [
        "http://fixture.invalid",
        "https://",
        "https://fixture..invalid",
        "https://fixture.invalid:65536",
        "https://user:pass@fixture.invalid",
        "https://fixture.invalid?token=synthetic",
        "https://fixture.invalid/#access_token=synthetic",
        "https://fixture.invalid/token/synthetic",
        "https://fixture.invalid/refresh_token/synthetic",
        "https://fixture.invalid/access-token/synthetic",
        "https://fixture.invalid/auth/RefreshToken/synthetic",
        "https://fixture.invalid/ACCESS.ToKeN/synthetic",
        "https://fixture.invalid/access~to_ken/synthetic",
        "https://fixture.invalid/API-Key/synthetic",
        "https://fixture.invalid/%3Ftoken%3Dsynthetic",
        "https://fixture.invalid/path",
    ] {
        let mut target = super::tests::target();
        target.origin = url.into();
        assert!(!target.is_valid());
        if url.ends_with("/path") {
            continue;
        }
        let mut b = bindings(NAVIGATE_ID, "session_a");
        b.inputs.insert("url".into(), Input::Text(url.into()));
        assert_eq!(
            Action::catalog(NAVIGATE_ID, VERSION, b),
            Err(EditError::InvalidBinding)
        );
        let mut bad = wire(&d);
        bad["body"][1]["inputs"]["url"]["value"]["value"] = json!(url);
        read_only(&bad);
    }
}

#[test]
fn tab_frame_and_navigation_ownership_are_atomic() {
    let mut d = draft();
    append(&mut d, "launch", LAUNCH_ID);
    append(&mut d, "navigate", NAVIGATE_ID);
    append(&mut d, "read", GET_TEXT_ID);
    d.dispatch(insert(
        gap(&d),
        "second",
        LAUNCH_ID,
        bindings(LAUNCH_ID, "session_b"),
    ))
    .unwrap();
    for (session, tab, origin) in [
        ("session_b", "tab-1", "https://fixture.invalid"),
        ("session_a", "tab-2", "https://fixture.invalid"),
        ("session_a", "tab-1", "https://another.invalid"),
    ] {
        let mut b = bindings(WAIT_ID, session);
        let mut target = super::tests::target();
        target.tab = tab.into();
        target.origin = origin.into();
        b.inputs.insert("target".into(), Input::TargetRef(target));
        let cmd = insert(gap(&d), "invalid", WAIT_ID, b);
        refused(&mut d, cmd);
    }
}

#[test]
fn profiles_close_keys_and_bound_wait_literals() {
    for action in ACTIONS {
        let mut b = bindings(action, "session_a");
        Action::catalog(action, VERSION, b.clone()).unwrap();
        b.inputs.insert("unknown".into(), Input::Boolean(true));
        assert_eq!(
            Action::catalog(action, VERSION, b),
            Err(EditError::InvalidBinding)
        );
    }
    for (key, input) in [
        ("timeout", duration("0")),
        ("timeout", duration("3600001")),
        ("timeout", duration("18446744073709551616")),
        ("stable_ms", duration("0")),
        ("stable_ms", duration("1001")),
        ("expected", Input::Text("unused".into())),
        ("condition", Input::Text("value_equals".into())),
        ("condition", Input::Text("text_contains".into())),
    ] {
        let mut b = bindings(WAIT_ID, "session_a");
        b.inputs.insert(key.into(), input);
        assert_eq!(
            Action::catalog(WAIT_ID, VERSION, b),
            Err(EditError::InvalidBinding)
        );
    }
    let mut b = bindings(WAIT_ID, "session_a");
    b.inputs.insert("timeout".into(), duration("3600000"));
    b.inputs.insert("stable_ms".into(), duration("60000"));
    Action::catalog(WAIT_ID, VERSION, b.clone()).unwrap();
    b.inputs.insert("stable_ms".into(), duration("60001"));
    assert_eq!(
        Action::catalog(WAIT_ID, VERSION, b),
        Err(EditError::InvalidBinding)
    );
}
