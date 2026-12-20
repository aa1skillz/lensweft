//! Initial notification authoring is only persisted workflow data.
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Action, Bindings, Command, EditError, EditorSession, Id, Input, InsertionSlot, Scalar, Scope,
    Variable, WorkflowDocument,
};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn editor() -> EditorSession {
    EditorSession::new(
        WorkflowDocument::with_variables(
            id("notification_only"),
            7,
            vec![],
            vec![Variable {
                id: id("message_input"),
                name: "Notification message".into(),
                ty: Scalar::Text,
                scope: Scope::Input,
            }],
        )
        .unwrap(),
    )
}

fn insert(revision: u64, title: String, message: Input) -> Command {
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("notification_only"),
            revision,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("notification"),
        action: Action::catalog(
            "system.notify",
            1,
            Bindings {
                inputs: [
                    ("title".into(), Input::Text(title)),
                    ("message".into(), message),
                ]
                .into(),
                outputs: Default::default(),
            },
        )
        .unwrap(),
    }
}

#[test]
fn workflow_notify_initial_insert_rejects_encoded_growth_without_publishing() {
    let oversized = || "\"".repeat(MAX_WORKFLOW_BYTES / 2);
    let insert_at = |rev| insert(rev, oversized(), Input::Variable(id("message_input")));

    // Delimiter escaping crosses the wire boundary. The bare in-memory Editor
    // has no persistence contract, so this same valid action is accepted there.
    let mut bare = editor();
    bare.dispatch(insert_at(7)).unwrap();
    assert_eq!(bare.undo_depth(), 1);
    assert!(matches!(
        WorkflowDraft::new("Notification", bare).to_bytes(),
        Err(WorkflowError::TooLarge)
    ));

    let mut draft = WorkflowDraft::new("Notification", editor());
    let original = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch_with_diagnostic(insert_at(6)),
        Err(DraftEditError::Edit(EditError::StaleRevision {
            expected: 6,
            actual: 7,
        }))
    );
    assert_eq!(
        draft.dispatch_with_diagnostic(insert_at(7)),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.to_bytes().unwrap(), original);
}

#[test]
fn workflow_notify_initial_insert_reopens_opaque_text_and_undoes_once() {
    let mut draft = WorkflowDraft::new("Notification", editor());
    let doc = draft.editor().document().clone();
    let root = draft.editor().history_state();
    let message = Input::Variable(id("message_input"));
    let title = "  Việt  \n  exact  ";
    draft.dispatch(insert(7, title.into(), message)).unwrap();
    let saved = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
        panic!("exact v1 notification must remain editable workflow data");
    };
    assert_eq!(reopened.to_bytes().unwrap(), saved);
    let wire: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(wire["body"][0]["action"], "system.notify");
    assert_eq!(wire["body"][0]["version"], 1);
    assert_eq!(wire["body"][0]["inputs"]["title"]["value"]["value"], title);
    assert_eq!(wire["body"][0]["inputs"]["message"]["id"], "message_input");
    assert_eq!(wire["body"][0]["outputs"], serde_json::json!({}));
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().variables(), doc.variables());
    assert_eq!(draft.editor().document().body(), doc.body());
    assert_eq!(draft.editor().history_state(), root);
    assert_eq!(draft.editor().undo_depth(), 0);
}
