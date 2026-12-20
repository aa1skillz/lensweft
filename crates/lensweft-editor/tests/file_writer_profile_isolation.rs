//! Exact compatibility fence for sharing Excel Create File validation.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use serde_json::{json, Value};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn draft() -> WorkflowDraft {
    let vars = [
        ("source_table", Scalar::DataTable, Scope::Input),
        ("file_result", Scalar::FilePath, Scope::Output),
    ]
    .map(|(raw, ty, scope)| Variable {
        id: id(raw),
        name: "Shared caption".into(),
        ty,
        scope,
    })
    .into();
    WorkflowDraft::new(
        "Inert producer compatibility",
        EditorSession::new(
            WorkflowDocument::with_variables(id("write_compat"), 7, vec![], vars).unwrap(),
        ),
    )
}

#[test]
fn bounded_excel_path_rule_must_not_change_existing_csv_or_file_write_text_wire() {
    // Deliberately just one byte beyond the newly proposed Excel profile's
    // decoded limit. The existing two narrower authoring routes were never
    // specified with that limit and must keep this accepted opaque literal.
    let path = " ".to_owned() + &"é".repeat(511) + " z";
    assert_eq!(path.len(), 1025);
    for (action_id, policy, wrong_policy) in [
        ("csv.write", "fail", "fail_if_exists"),
        ("file.write_text", "fail_if_exists", "fail"),
    ] {
        let mut approved = Bindings {
            inputs: [
                ("path".into(), Input::FilePath(path.clone())),
                ("collision".into(), Input::Text(policy.into())),
            ]
            .into(),
            outputs: [("file".into(), id("file_result"))].into(),
        };
        if action_id == "csv.write" {
            approved
                .inputs
                .insert("table".into(), Input::Variable(id("source_table")));
        } else {
            approved
                .inputs
                .insert("text".into(), Input::Text("unchanged".into()));
        }
        let mut wrong = approved.clone();
        wrong
            .inputs
            .insert("collision".into(), Input::Text(wrong_policy.into()));
        assert!(
            Action::catalog(action_id, 1, wrong).is_err(),
            "{action_id}: an adjacent producer's explicit policy is never an alias",
        );

        let mut draft = draft();
        let before: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: id("write_compat"),
                    revision: 7,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: id("authored"),
                action: Action::catalog(action_id, 1, approved).unwrap(),
            })
            .unwrap();
        let bytes = draft.to_bytes().unwrap();
        let wire: Value = serde_json::from_slice(&bytes).unwrap();
        let step = &wire["body"][0];
        assert_eq!(step["action"], action_id);
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"]["path"],
            json!({"kind":"literal","value":{"type":"FilePath","value":path}}),
        );
        assert_eq!(
            step["inputs"]["collision"],
            json!({"kind":"literal","value":{"type":"Text","value":policy}}),
        );
        assert!(step["inputs"].get("delimiter").is_none());
        assert!(step["inputs"].get("encoding").is_none());
        assert!(step["inputs"].get("sheet").is_none());
        assert_eq!(step["outputs"], json!({"file":"file_result"}));
        assert_eq!(wire["variables"], before["variables"]);
        assert_eq!(wire["resources"], before["resources"]);
        assert_eq!(draft.editor().undo_depth(), 1);

        let Ok(OpenedWorkflow::Editable(saved)) = decode(&bytes) else {
            panic!("{action_id}: prior long opaque path must still reopen");
        };
        assert_eq!(saved.to_bytes().unwrap(), bytes);
        draft.dispatch(Command::Undo).unwrap();
        let mut undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(undone["revision"], 9);
        undone["revision"] = before["revision"].clone();
        assert_eq!(undone, before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}
