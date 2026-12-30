//! An input can keep a value in the file, so that a run does not ask for it.
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft},
    Command, Date, EditError, Id, SavedValue, Scalar, Scope, Variable, SET_VARIABLE_TEXT_MAX_BYTES,
};
use serde_json::{json, Value};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn wire() -> Value {
    json!({
        "schema_version": 1, "workflow_id": "wf", "name": "Saved", "revision": 1,
        "resources": [], "layout": {"positions": {}},
        "subflows": [{
            "id": "sub", "name": "Sub", "layout": {"positions": {}}, "body": [],
            "variables": [{"id": "given", "name": "Given", "type": "Text", "scope": "input"}]
        }],
        "variables": [
            {"id": "shop", "name": "Shop", "type": "Text", "scope": "input"},
            {"id": "days", "name": "Days", "type": "Integer", "scope": "input"},
            {"id": "late", "name": "Late", "type": "Boolean", "scope": "input"},
            {"id": "from", "name": "From", "type": "Date", "scope": "input"},
            {"id": "file", "name": "File", "type": "FilePath", "scope": "input"},
            {"id": "clean", "name": "Clean", "type": "Text", "scope": "local"}
        ],
        "body": [{
            "kind": "action", "id": "trim", "action": "text.trim", "version": 1,
            "inputs": {"text": {"kind": "variable", "id": "shop"}},
            "outputs": {"text": "clean"}
        }]
    })
}

fn open(wire: &Value) -> Option<WorkflowDraft> {
    match decode(&serde_json::to_vec(wire).unwrap()) {
        Ok(OpenedWorkflow::Editable(draft)) => Some(draft),
        _ => None,
    }
}

fn set(
    draft: &mut WorkflowDraft,
    variable: &str,
    value: Option<SavedValue>,
) -> Result<(), DraftEditError> {
    let document = draft.editor().document();
    let (workflow, revision) = (document.id().clone(), document.revision());
    draft.dispatch_with_diagnostic(Command::SetSavedValue {
        workflow,
        revision,
        variable: id(variable),
        value,
    })
}

fn all() -> [(&'static str, SavedValue); 4] {
    [
        ("shop", SavedValue::Text(" Kho \"A\"\nĐà Lạt ".into())),
        ("days", SavedValue::Integer(i64::MIN)),
        ("late", SavedValue::Boolean(false)),
        (
            "from",
            SavedValue::Date(Date::from_wire("2026-01-01").unwrap()),
        ),
    ]
}

#[test]
fn every_kind_of_value_comes_back_from_the_file_as_it_was() {
    let mut draft = open(&wire()).unwrap();
    for (variable, value) in all() {
        set(&mut draft, variable, Some(value)).unwrap();
    }
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(back) = decode(&bytes).unwrap() else {
        panic!("it opens for editing");
    };
    for (variable, value) in all() {
        let document = back.editor().document();
        assert_eq!(document.saved_value(&id(variable)), Some(&value));
    }
    assert_eq!(back.to_bytes().unwrap(), bytes);
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        saved["variables"][3]["default"],
        json!({"type": "Date", "value": "2026-01-01"})
    );
    // What has no value is written as it always was.
    assert_eq!(saved["variables"][4], wire()["variables"][4]);
    assert_eq!(saved["subflows"], wire()["subflows"]);
}

#[test]
fn each_change_is_one_undo_and_no_change_is_none() {
    let mut draft = open(&wire()).unwrap();
    let days = |draft: &WorkflowDraft| {
        let document = draft.editor().document();
        document.saved_value(&id("days")).cloned()
    };
    let revision = |draft: &WorkflowDraft| draft.editor().document().revision();
    set(&mut draft, "days", Some(SavedValue::Integer(7))).unwrap();
    set(&mut draft, "days", Some(SavedValue::Integer(30))).unwrap();
    let before = revision(&draft);
    set(&mut draft, "days", Some(SavedValue::Integer(30))).unwrap();
    assert_eq!(revision(&draft), before);
    set(&mut draft, "days", None).unwrap();
    assert_eq!(days(&draft), None);
    for wanted in [Some(30), Some(7), None] {
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(days(&draft), wanted.map(SavedValue::Integer));
    }
    assert!(draft.dispatch(Command::Undo).is_err());
}

#[test]
fn only_an_input_takes_one_and_only_of_its_own_type() {
    let mut draft = open(&wire()).unwrap();
    let before = draft.to_bytes().unwrap();
    let text = |words: &str| Some(SavedValue::Text(words.into()));
    let long = "x".repeat(SET_VARIABLE_TEXT_MAX_BYTES + 1);
    let refused = [
        ("clean", text("a"), EditError::InvalidScope),
        ("nowhere", text("a"), EditError::InvalidScope),
        ("nowhere", None, EditError::InvalidScope),
        ("given", text("a"), EditError::InvalidScope),
        ("file", text("C:\\a.csv"), EditError::InvalidBinding),
        ("days", text("7"), EditError::InvalidBinding),
        (
            "shop",
            text(&long),
            EditError::TextLimit {
                max_bytes: SET_VARIABLE_TEXT_MAX_BYTES,
            },
        ),
    ];
    for (variable, value, error) in refused {
        let answer = set(&mut draft, variable, value);
        assert_eq!(answer, Err(DraftEditError::Edit(error)), "{variable}");
    }
    assert_eq!(draft.to_bytes().unwrap(), before);
    set(&mut draft, "shop", text(&long[1..])).unwrap();
}

#[test]
fn a_file_with_any_other_form_is_not_edited() {
    let odd = [
        (0, json!({"type": "Text", "value": 7})),
        (0, json!({"type": "Integer", "value": 7})),
        (0, json!({"type": "Text", "value": "a", "note": "b"})),
        (0, json!({"type": "Text"})),
        (0, json!("a")),
        (0, Value::Null),
        (
            0,
            json!({"type": "Text", "value": "x".repeat(SET_VARIABLE_TEXT_MAX_BYTES + 1)}),
        ),
        (1, json!({"type": "Integer", "value": "7"})),
        (1, json!({"type": "Integer", "value": 7.0})),
        (3, json!({"type": "Date", "value": "2026-02-30"})),
        (4, json!({"type": "FilePath", "value": "C:\\a.csv"})),
        (5, json!({"type": "Text", "value": "a"})),
    ];
    for (at, default) in odd {
        let mut wire = wire();
        wire["variables"][at]["default"] = default.clone();
        let bytes = serde_json::to_vec(&wire).unwrap();
        let Ok(OpenedWorkflow::ReadOnly(kept)) = decode(&bytes) else {
            panic!("{at} {default}: it must stay read-only");
        };
        assert_eq!(kept.original_bytes(), bytes);
    }
    let mut inside = wire();
    inside["subflows"][0]["variables"][0]["default"] = json!({"type": "Text", "value": "a"});
    assert!(open(&inside).is_none());
}

#[test]
fn an_edit_of_the_subflows_keeps_the_values() {
    let mut draft = open(&wire()).unwrap();
    set(&mut draft, "days", Some(SavedValue::Integer(7))).unwrap();
    let document = draft.editor().document();
    let edit = Command::SetSubflows {
        workflow: document.id().clone(),
        revision: document.revision(),
        subflows: vec![],
    };
    draft.dispatch(edit).unwrap();
    let document = draft.editor().document();
    assert!(document.subflows().is_empty());
    assert_eq!(
        document.saved_value(&id("days")),
        Some(&SavedValue::Integer(7))
    );
}

fn new_input(ty: Scalar) -> Variable {
    Variable {
        id: id("extra"),
        name: "Extra".into(),
        ty,
        scope: Scope::Input,
    }
}

#[test]
fn subflow_defaults_are_refused_without_changing_the_parent() {
    let mut parent = open(&wire()).unwrap();
    set(&mut parent, "days", Some(SavedValue::Integer(7))).unwrap();
    set(&mut parent, "days", Some(SavedValue::Integer(8))).unwrap();
    parent.dispatch(Command::Undo).unwrap();
    let before = parent.to_bytes().unwrap();
    let history = parent.editor().history_state();
    let depth = parent.editor().undo_depth();
    let revision = parent.editor().document().revision();

    let mut child = parent.open_subflow(&id("sub")).unwrap();
    child
        .dispatch(Command::DeclareWorkflowInputWithDefault {
            workflow: id("sub"),
            revision: child.editor().document().revision(),
            variable: new_input(Scalar::Boolean),
            value: Some(SavedValue::Boolean(false)),
        })
        .unwrap();
    let apply = |child: &WorkflowDraft| Command::SetSubflows {
        workflow: id("wf"),
        revision,
        subflows: vec![child.as_subflow()],
    };
    let refused = Err(DraftEditError::Edit(EditError::InvalidScope));
    assert_eq!(parent.would_take(apply(&child)), refused);
    assert_eq!(parent.dispatch_with_diagnostic(apply(&child)), refused);
    assert_eq!(parent.to_bytes().unwrap(), before);
    assert_eq!(parent.editor().history_state(), history);
    assert_eq!(parent.editor().undo_depth(), depth);
    assert!(parent.can_redo());

    set(&mut child, "extra", None).unwrap();
    parent.dispatch(apply(&child)).unwrap();
    let bytes = parent.to_bytes().unwrap();
    let OpenedWorkflow::Editable(back) = decode(&bytes).unwrap() else {
        panic!("subflow without defaults must reopen for editing");
    };
    assert_eq!(back.to_bytes().unwrap(), bytes);
    assert_eq!(
        back.editor().document().saved_value(&id("days")),
        Some(&SavedValue::Integer(7))
    );
    let child = back.open_subflow(&id("sub")).unwrap();
    assert_eq!(
        child.editor().document().variables().last(),
        Some(&new_input(Scalar::Boolean))
    );
}

#[test]
fn declare_and_save_is_one_edit_and_reopens_with_the_same_id_and_value() {
    for (ty, value) in [
        (Scalar::Text, None),
        (Scalar::Text, Some(SavedValue::Text(String::new()))),
        (Scalar::Boolean, Some(SavedValue::Boolean(false))),
        (Scalar::Integer, Some(SavedValue::Integer(0))),
        (
            Scalar::Date,
            Some(SavedValue::Date(Date::from_wire("2026-01-01").unwrap())),
        ),
        (Scalar::FilePath, None),
    ] {
        let mut draft = open(&wire()).unwrap();
        let variable = new_input(ty);
        let check = |draft: &WorkflowDraft| {
            let doc = draft.editor().document();
            assert_eq!(doc.variables().last(), Some(&variable));
            assert_eq!(doc.saved_value(&variable.id), value.as_ref());
        };
        draft
            .dispatch(Command::DeclareWorkflowInputWithDefault {
                workflow: id("wf"),
                revision: 1,
                variable: variable.clone(),
                value: value.clone(),
            })
            .unwrap();
        check(&draft);
        assert_eq!(draft.editor().document().revision(), 2);
        assert_eq!(draft.editor().undo_depth(), 1);
        let bytes = draft.to_bytes().unwrap();
        let saved: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            saved["variables"][6].get("default").is_some(),
            value.is_some()
        );
        let back = open(&saved).unwrap();
        check(&back);
        assert_eq!(back.to_bytes().unwrap(), bytes);

        draft.dispatch(Command::Undo).unwrap();
        let doc = draft.editor().document();
        assert_eq!(doc.revision(), 3);
        assert!(!doc.variables().iter().any(|v| v.id == variable.id));
        assert_eq!(doc.saved_value(&variable.id), None);
        assert_eq!(draft.editor().undo_depth(), 0);
        draft.redo().unwrap();
        check(&draft);
        assert_eq!(draft.editor().document().revision(), 4);
        assert_eq!(draft.editor().undo_depth(), 1);
    }
}

#[test]
fn rejected_input_and_default_leave_bytes_history_and_redo_untouched() {
    let mut draft = open(&wire()).unwrap();
    set(&mut draft, "days", Some(SavedValue::Integer(7))).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let revision = draft.editor().document().revision();
    let input = new_input(Scalar::Text);
    for (workflow, target, variable, value, error) in [
        (
            "other",
            revision,
            input.clone(),
            None,
            EditError::WrongWorkflow,
        ),
        (
            "wf",
            1,
            input.clone(),
            None,
            EditError::StaleRevision {
                expected: 1,
                actual: revision,
            },
        ),
        (
            "wf",
            revision,
            input.clone(),
            Some(SavedValue::Integer(0)),
            EditError::InvalidBinding,
        ),
        (
            "wf",
            revision,
            new_input(Scalar::FilePath),
            Some(SavedValue::Text(String::new())),
            EditError::InvalidBinding,
        ),
        (
            "wf",
            revision,
            Variable {
                scope: Scope::Local,
                ..input.clone()
            },
            None,
            EditError::InvalidScope,
        ),
        (
            "wf",
            revision,
            Variable {
                id: id("shop"),
                ..input.clone()
            },
            Some(SavedValue::Text(String::new())),
            EditError::InvalidId,
        ),
        (
            "wf",
            revision,
            input.clone(),
            Some(SavedValue::Text(
                "x".repeat(SET_VARIABLE_TEXT_MAX_BYTES + 1),
            )),
            EditError::TextLimit {
                max_bytes: SET_VARIABLE_TEXT_MAX_BYTES,
            },
        ),
        (
            "wf",
            revision,
            Variable {
                name: "x".repeat(lensweft_editor::workflow::MAX_WORKFLOW_BYTES),
                ..input
            },
            Some(SavedValue::Text(String::new())),
            EditError::InvalidBinding,
        ),
    ] {
        let command = Command::DeclareWorkflowInputWithDefault {
            workflow: id(workflow),
            revision: target,
            variable,
            value,
        };
        assert_eq!(draft.dispatch(command), Err(error));
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.can_redo());
    }
    draft.redo().unwrap();
    assert_eq!(
        draft.editor().document().saved_value(&id("days")),
        Some(&SavedValue::Integer(7))
    );
}
