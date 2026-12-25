//! A declared variable gets another name; its ID and its bindings stay.
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft},
    Command, EditError, Id,
};
use serde_json::json;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn open(bytes: &[u8]) -> WorkflowDraft {
    match decode(bytes).unwrap() {
        OpenedWorkflow::Editable(draft) => draft,
        _ => panic!("it opens for editing"),
    }
}

fn draft() -> WorkflowDraft {
    let wire = json!({
        "schema_version": 1, "workflow_id": "wf", "name": "Rename", "revision": 1,
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id": "start", "name": "Start", "type": "Text", "scope": "input"},
            {"id": "clean", "name": "Clean", "type": "Text", "scope": "local"}
        ],
        "body": [{
            "kind": "action", "id": "trim", "action": "text.trim", "version": 1,
            "inputs": {"text": {"kind": "variable", "id": "start"}},
            "outputs": {"text": "clean"}
        }]
    });
    open(&serde_json::to_vec(&wire).unwrap())
}

fn rename(draft: &mut WorkflowDraft, variable: &str, name: &str) -> Result<(), DraftEditError> {
    let document = draft.editor().document();
    let (workflow, revision) = (document.id().clone(), document.revision());
    draft.dispatch_with_diagnostic(Command::RenameVariable {
        workflow,
        revision,
        variable: id(variable),
        name: name.into(),
    })
}

fn names(draft: &WorkflowDraft) -> Vec<String> {
    let saved = open(&draft.to_bytes().unwrap());
    assert_eq!(
        saved.editor().document().variables(),
        draft.editor().document().variables()
    );
    let all = draft.editor().document().variables().iter();
    all.map(|one| format!("{}={}", one.id.as_str(), one.name))
        .collect()
}

#[test]
fn a_new_name_keeps_the_id_and_the_steps_and_one_undo_brings_the_old_one_back() {
    let mut draft = draft();
    let body = draft.editor().document().body().to_vec();
    rename(&mut draft, "start", "Đơn hàng").unwrap();
    rename(&mut draft, "clean", "Tidy").unwrap();
    assert_eq!(names(&draft), ["start=Đơn hàng", "clean=Tidy"]);
    assert_eq!(draft.editor().document().body(), body);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(names(&draft), ["start=Đơn hàng", "clean=Clean"]);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(names(&draft), ["start=Start", "clean=Clean"]);
}

#[test]
fn a_name_that_cannot_be_and_an_unknown_variable_change_nothing() {
    let mut draft = draft();
    let revision = draft.editor().document().revision();
    for name in ["", " ", " Clean", "Clean ", "a\nb", "CLEAN"] {
        assert_eq!(
            rename(&mut draft, "start", name),
            Err(DraftEditError::Edit(EditError::InvalidVariableName)),
            "{name:?}"
        );
    }
    assert!(rename(&mut draft, "nobody", "Other").is_err());
    // The same name is no edit, another case of its own name is one.
    rename(&mut draft, "start", "Start").unwrap();
    assert_eq!(draft.editor().document().revision(), revision);
    rename(&mut draft, "start", "START").unwrap();
    assert_eq!(names(&draft), ["start=START", "clean=Clean"]);
}
