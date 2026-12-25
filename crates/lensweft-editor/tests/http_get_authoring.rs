//! `http.request` version 2 as a step that is added, saved, edited and undone.
use lensweft_catalog::{HTTP_GET_VERSION, HTTP_REQUEST_ID};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditorSession, Id, Input, InsertionSlot, Scalar,
    Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn text(text: &str) -> Input {
    Input::Text(text.into())
}

fn blank() -> WorkflowDraft {
    let variable = |name: &str, ty, scope| Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    };
    let variables = vec![
        variable("where", Scalar::Text, Scope::Input),
        variable("many", Scalar::Integer, Scope::Input),
        variable("answer", Scalar::Text, Scope::Local),
        variable("count", Scalar::Integer, Scope::Local),
    ];
    let document = WorkflowDocument::with_variables(id("invoices"), 1, vec![], variables);
    WorkflowDraft::new("Invoices", EditorSession::new(document.unwrap()))
}

fn bindings(inputs: &[(&str, Input)], to: &str) -> Bindings {
    Bindings {
        inputs: inputs
            .iter()
            .map(|(key, input)| ((*key).into(), input.clone()))
            .collect(),
        outputs: [("text".into(), id(to))].into(),
    }
}

fn add(draft: &mut WorkflowDraft, bindings: Bindings) -> bool {
    let Ok(action) = Action::catalog(HTTP_REQUEST_ID, HTTP_GET_VERSION, bindings) else {
        return false;
    };
    let slot = InsertionSlot {
        workflow: id("invoices"),
        revision: draft.editor().document().revision(),
        scope: vec![],
        left: None,
        right: None,
    };
    let command = Command::InsertAction {
        slot,
        node_id: id("get"),
        action,
    };
    draft.dispatch(command).is_ok()
}

#[test]
fn a_step_is_added_saved_opened_edited_and_undone() {
    let mut draft = blank();
    let before = draft.to_bytes().unwrap();
    let inputs = [
        ("host", text("api.example.com")),
        ("path", Input::Variable(id("where"))),
        ("connection", text("invoice-service")),
        ("timeout", Input::Integer(60)),
    ];
    assert!(add(&mut draft, bindings(&inputs, "answer")));
    let saved = draft.to_bytes().unwrap();
    let wire: Value = serde_json::from_slice(&saved).unwrap();
    let step = &wire["body"][0];
    assert_eq!(step["version"], HTTP_GET_VERSION);
    assert_eq!(
        step["inputs"]["timeout"],
        json!({"kind":"literal","value":{"type":"Integer","value":60}})
    );
    let OpenedWorkflow::Editable(mut again) = decode(&saved).unwrap() else {
        panic!("a saved step can be edited again")
    };
    assert_eq!(again.to_bytes().unwrap(), saved);

    let change = Change::Input {
        key: "path".into(),
        value: Some(text("/v1/orders?open=1")),
    };
    let command = Command::SetBinding {
        workflow: id("invoices"),
        revision: again.editor().document().revision(),
        node_id: id("get"),
        binding: Binding::Field {
            action: HTTP_REQUEST_ID.into(),
            version: HTTP_GET_VERSION,
            change,
        },
    };
    again.dispatch(command).unwrap();
    assert!(String::from_utf8(again.to_bytes().unwrap())
        .unwrap()
        .contains("/v1/orders?open=1"));
    draft.dispatch(Command::Undo).unwrap();
    let back: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(
        back["body"],
        serde_json::from_slice::<Value>(&before).unwrap()["body"]
    );
}

#[test]
fn only_the_path_can_come_from_a_variable() {
    let host = || ("host", text("api.example.com"));
    let path = || ("path", text("/"));
    let variable = || Input::Variable(id("where"));
    for (inputs, to) in [
        (vec![("host", variable()), path()], "answer"),
        (vec![host(), path(), ("connection", variable())], "answer"),
        (
            vec![host(), path(), ("timeout", Input::Variable(id("many")))],
            "answer",
        ),
        (
            vec![host(), path(), ("timeout", Input::Integer(0))],
            "answer",
        ),
        (vec![host(), path(), ("method", text("POST"))], "answer"),
        (vec![host(), path(), ("body", text("{}"))], "answer"),
        (vec![host()], "answer"),
        (vec![path()], "answer"),
        (vec![("host", text(" ")), path()], "answer"),
        (
            vec![host(), ("path", Input::Variable(id("many")))],
            "answer",
        ),
        (
            vec![host(), ("path", Input::Variable(id("answer")))],
            "answer",
        ),
        (vec![host(), path()], "count"),
        (vec![host(), path()], "where"),
    ] {
        let mut draft = blank();
        let before = draft.to_bytes().unwrap();
        assert!(!add(&mut draft, bindings(&inputs, to)), "{inputs:?} {to}");
        assert_eq!(draft.to_bytes().unwrap(), before);
    }
}
