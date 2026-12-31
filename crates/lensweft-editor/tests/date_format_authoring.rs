//! Scoped Date Format v1 authoring on the existing Date/Text wire, no execution.
use lensweft_catalog::{availability, resolve, Availability, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, open, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, Date, EditError, Id, Input, InsertionSlot, Scalar,
    Scope, Variable,
};
use serde_json::{json, Value};

mod own_result;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn fixture(max_size: bool) -> WorkflowDraft {
    let mut raw = json!({
        "schema_version":1, "workflow_id":"date_format_literal", "name":"Synthetic Date Format",
        "revision":7, "resources":[], "subflows":[], "body":[],
        "variables":[
            {"id":"format_input","name":"Same","type":"Text","scope":"input"},
            {"id":"locale_input","name":"Same","type":"Text","scope":"input"},
            {"id":"date_input","name":"Same","type":"Date","scope":"input"},
            {"id":"local_text","name":"Same","type":"Text","scope":"local"},
            {"id":"output_text","name":"Same","type":"Text","scope":"output"},
            {"id":"output_date","name":"Same","type":"Date","scope":"output"}],
        "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]}
    });
    if max_size {
        let overhead = serde_json::to_vec(&raw).unwrap().len() - 1;
        raw["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - overhead));
    }
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&raw).unwrap()).unwrap()
    else {
        panic!("exact already supported source state");
    };
    draft
}
fn bindings(locale: Option<Input>, destination: &str) -> Bindings {
    let mut inputs = [
        (
            "value".into(),
            Input::Date(Date::from_wire("2000-02-29").unwrap()),
        ),
        (
            "format".into(),
            Input::Text("  opaque 0007 \t\r\n  ".into()),
        ),
    ]
    .into_iter()
    .collect::<std::collections::BTreeMap<_, _>>();
    if let Some(locale) = locale {
        inputs.insert("locale".into(), locale);
    }
    Bindings {
        inputs,
        outputs: [("text".into(), id(destination))].into(),
    }
}
fn insert_at(revision: u64) -> InsertionSlot {
    InsertionSlot {
        workflow: id("date_format_literal"),
        revision,
        scope: vec![],
        left: None,
        right: None,
    }
}
fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: insert_at(7),
        node_id: id("format_date"),
        action,
    }
}
fn field(revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("date_format_literal"),
        revision,
        node_id: id("format_date"),
        binding: Binding::Field {
            action: "date.format".into(),
            version: 1,
            change,
        },
    }
}
fn input(key: &str, value: Option<Input>) -> Change {
    Change::Input {
        key: key.into(),
        value,
    }
}
fn snapshot(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

#[test]
fn exact_date_literal_and_opaque_text_preserve_omission_and_empty_locale() {
    let registry = resolve("date.format", Some(1)).unwrap();
    let Kind::Action(action) = &registry.kind else {
        panic!("exact descriptor")
    };
    assert_eq!(action.fields[0].ty, FieldType::Any);
    assert_eq!(action.fields[0].role, Role::Input);
    assert_eq!(
        availability("date.format", Some(1)),
        Availability::Unsupported
    );

    for locale in [
        None,
        Some(Input::Text(String::new())),
        Some(Input::Text("  user-locale ́  ".into())),
    ] {
        let mut draft = fixture(false);
        let action = Action::catalog("date.format", 1, bindings(locale.clone(), "output_text"))
            .expect("the existing Date literal wire is the supported Any subset");
        draft.dispatch(insert(action)).unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let before = snapshot(&draft);
        let step = &before["body"][0];
        assert_eq!(
            step["inputs"]["value"],
            json!({"kind":"literal","value":{"type":"Date","value":"2000-02-29"}})
        );
        assert_eq!(
            step["inputs"]["format"],
            json!({"kind":"literal","value":{"type":"Text","value":"  opaque 0007 \t\r\n  "}})
        );
        assert_eq!(step["outputs"]["text"], "output_text");
        match locale {
            None => assert!(step["inputs"].get("locale").is_none()),
            Some(Input::Text(s)) => assert_eq!(
                step["inputs"]["locale"],
                json!({"kind":"literal","value":{"type":"Text","value":s}})
            ),
            _ => unreachable!(),
        }
        let file = tempfile::tempdir().unwrap();
        let path = file.path().join("date-format.lwflow");
        draft.save_as(&path).unwrap();
        let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
            panic!("existing Date/Text wire must reopen editable")
        };
        assert_eq!(snapshot(&reopened), before);
        assert_eq!(reopened.editor().undo_depth(), 0);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(snapshot(&draft)["body"], json!([]));
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

#[test]
fn literal_date_is_not_a_generic_any_conversion_or_implicit_reference() {
    for invalid in [
        Input::Text("2000-02-29".into()),
        Input::Boolean(false),
        Input::Variable(id("date_input")),
    ] {
        let mut b = bindings(None, "output_text");
        b.inputs.insert("value".into(), invalid);
        assert_eq!(
            Action::catalog("date.format", 1, b),
            Err(EditError::InvalidBinding)
        );
    }
    let mut b = bindings(None, "output_text");
    b.inputs.remove("format");
    assert_eq!(
        Action::catalog("date.format", 1, b),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        Action::catalog("date.format", 2, bindings(None, "output_text")),
        Err(EditError::InvalidBinding)
    );
    let mut b = bindings(None, "output_text");
    b.inputs.insert(
        "date".into(),
        Input::Date(Date::from_wire("2000-02-29").unwrap()),
    );
    assert_eq!(
        Action::catalog("date.format", 1, b),
        Err(EditError::InvalidBinding)
    );
}

#[test]
fn scoped_text_reference_output_and_revisions_remain_editor_checked() {
    let mut draft = fixture(false);
    let original = draft.to_bytes().unwrap();
    let action = Action::catalog("date.format", 1, bindings(None, "output_text")).unwrap();
    for to in ["format_input", "output_date"] {
        let wrong = Action::catalog("date.format", 1, bindings(None, to)).unwrap();
        assert!(draft.dispatch(insert(wrong)).is_err());
        assert_eq!(draft.to_bytes().unwrap(), original);
    }
    let new_local = Variable {
        id: id("new_text"),
        name: "Named result".into(),
        scope: Scope::Local,
        ty: Scalar::Text,
    };
    let ineligible = Action::catalog("date.format", 1, bindings(None, "new_text")).unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: insert_at(7),
            node_id: id("format_date"),
            action: ineligible,
            variables: vec![new_local],
        },
    );
    draft.dispatch(insert(action)).unwrap();
    let before = draft.to_bytes().unwrap();
    let original_history = draft.editor().history_state();
    assert!(matches!(
        draft.dispatch(field(7, input("locale", Some(Input::Text("vi".into()))))),
        Err(EditError::StaleRevision { .. })
    ));
    for variable in ["local_text", "date_input", "retired"] {
        assert!(draft
            .dispatch(field(
                8,
                input("format", Some(Input::Variable(id(variable))))
            ))
            .is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), original_history);
    }
    draft
        .dispatch(field(
            8,
            input("format", Some(Input::Variable(id("format_input")))),
        ))
        .unwrap();
    draft
        .dispatch(field(
            9,
            input("locale", Some(Input::Variable(id("locale_input")))),
        ))
        .unwrap();
    assert_eq!(
        snapshot(&draft)["body"][0]["inputs"]["format"]["id"],
        "format_input"
    );
    assert_eq!(
        snapshot(&draft)["body"][0]["inputs"]["locale"]["id"],
        "locale_input"
    );
    draft.dispatch(field(10, input("locale", None))).unwrap();
    assert!(snapshot(&draft)["body"][0]["inputs"]
        .get("locale")
        .is_none());
    assert_eq!(draft.editor().undo_depth(), 4);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(
        snapshot(&draft)["body"][0]["inputs"]["locale"]["id"],
        "locale_input"
    );
    assert_eq!(draft.editor().undo_depth(), 3);
}

#[test]
fn date_format_insertion_uses_existing_persisted_wire_limit() {
    let mut draft = fixture(true);
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let action = Action::catalog("date.format", 1, bindings(None, "output_text")).unwrap();
    assert_eq!(
        draft.dispatch_with_diagnostic(insert(action)),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn date_format_opaque_edit_is_fenced_before_publishing_unserializable_wire() {
    let mut draft = fixture(false);
    draft
        .dispatch(insert(
            Action::catalog("date.format", 1, bindings(None, "output_text")).unwrap(),
        ))
        .unwrap();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let raw = "\n".repeat(MAX_WORKFLOW_BYTES / 2);
    assert_eq!(
        draft.dispatch_with_diagnostic(field(8, input("format", Some(Input::Text(raw))))),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
}
