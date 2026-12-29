//! An independent synthetic joint size/depth control. No real workflow or file IO.
use std::collections::BTreeMap;

use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_JSON_DEPTH,
        MAX_WORKFLOW_BYTES,
    },
    Action, Bindings, Branch, BranchStep, Command, Id, Input, InsertionSlot,
};
use serde_json::{json, Value};

const LEVELS: usize = (MAX_JSON_DEPTH - 4) / 2;
const TEXT: &str = "  Đơn \"0007\"\t\u{0301}  ";
const DELIMITER: &str = "\t";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn fixture() -> Value {
    let mut leaf = json!({
        "kind":"action","id":"source","action":"clipboard.read","version":1,
        "inputs":{},"outputs":{"text":"dest"}
    });
    for i in (0..LEVELS).rev() {
        leaf = json!({
            "kind":"if","id":format!("gate{i}"),
            "condition":{"kind":"literal","value":{"type":"Boolean","value":false}},
            "then":[leaf],"else":[]
        });
    }
    json!({
        "schema_version":1,"workflow_id":"joint_bounds","name":"Nested","revision":0,
        "layout":{"positions":{}},"resources":[],"subflows":[],
        "variables":[
            {"id":"dest","name":"Text","type":"Text","scope":"local"},
            {"id":"parts","name":"Parts","type":"List","scope":"output"}
        ], "body":[leaf]
    })
}

fn literal(value: &str) -> Value {
    json!({"kind":"literal","value":{"type":"Text","value":value}})
}

fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("the untouched bounded fixture must be editable");
    };
    draft
}

fn action(action: &str, output: &str, dest: &str) -> (Action, Value) {
    let mut inputs = BTreeMap::from([("text".into(), Input::Text(TEXT.into()))]);
    let mut wire_inputs = json!({"text":literal(TEXT)});
    if action == "text.split" {
        inputs.insert("delimiter".into(), Input::Text(DELIMITER.into()));
        wire_inputs["delimiter"] = literal(DELIMITER);
    }
    let action_node = Action::catalog(
        action,
        1,
        Bindings {
            inputs,
            outputs: [(output.into(), id(dest))].into(),
        },
    )
    .unwrap();
    let wire_node = json!({
        "kind":"action","id":"inserted","action":action,"version":1,
        "inputs":wire_inputs,"outputs":{(output):dest}
    });
    (action_node, wire_node)
}

fn request(action: Action) -> Command {
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("joint_bounds"),
            revision: 0,
            scope: (0..LEVELS)
                .map(|i| BranchStep {
                    parent: id(&format!("gate{i}")),
                    branch: Branch::Then,
                })
                .collect(),
            left: Some(id("source")),
            right: None,
        },
        node_id: id("inserted"),
        action,
    }
}

fn root_request(action: Action, revision: u64) -> Command {
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("joint_bounds"),
            revision,
            scope: vec![],
            left: None,
            right: Some(id("gate0")),
        },
        node_id: id("root_inserted"),
        action,
    }
}

#[test]
fn ordinary_text_undo_recovers_through_too_deep_intermediate_state() {
    let (deep_step, _) = action("text.trim", "text", "dest");
    let (root_step, _) = action("text.trim", "text", "dest");
    let mut draft = editable(&serde_json::to_vec(&fixture()).unwrap());
    draft.dispatch(request(deep_step)).unwrap();
    assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooDeep)));
    draft
        .dispatch(root_request(root_step, 1))
        .expect("root edit remains authorable");
    draft.dispatch(Command::Undo).unwrap();
    assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooDeep)));
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    assert!(draft.to_bytes().is_ok());
    assert!(draft.editor().document().body().len() == 1);
}

#[test]
fn log_undo_recovers_through_too_deep_intermediate_state() {
    let mut draft = editable(&serde_json::to_vec(&fixture()).unwrap());
    let original = draft.editor().document().clone();
    let initial = draft.editor().history_state();
    let log = Action::Log {
        message: "x".into(),
    };
    draft.dispatch(request(log.clone())).unwrap();
    let intermediate = draft.editor().history_state();
    assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooDeep)));
    draft.dispatch(root_request(log, 1)).unwrap();
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), intermediate);
    assert_eq!(draft.editor().undo_depth(), 1);
    assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooDeep)));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), initial);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(
        editable(&draft.to_bytes().unwrap())
            .editor()
            .document()
            .body(),
        original.body()
    );
}

#[test]
fn deep_log_undo_checks_exact_capacity_before_changing_history() {
    let node = json!({
        "kind":"action","id":"inserted","action":"system.log","version":1,
        "inputs":{"message":literal("x")},"outputs":{}
    });
    for extra in [1, 0] {
        let mut draft = pad_for_candidate(node.clone(), extra);
        let log = Action::Log {
            message: "x".into(),
        };
        draft.dispatch(request(log.clone())).unwrap();
        draft.dispatch(root_request(log, 1)).unwrap();
        let before = draft.editor().document().clone();
        let history = draft.editor().history_state();
        let result = draft.dispatch_with_diagnostic(Command::Undo);
        if extra == 0 {
            result.unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
        } else {
            assert_eq!(result, Err(DraftEditError::WireTooLarge));
            assert_eq!(draft.editor().document(), &before);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 2);
        }
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooDeep)));
    }
}

fn pad_for_candidate(node: Value, extra: usize) -> WorkflowDraft {
    let mut original = fixture();
    let mut projected = original.clone();
    projected["revision"] = json!(1);
    let mut branch = &mut projected["body"];
    for _ in 0..LEVELS {
        branch = &mut branch[0]["then"];
    }
    branch.as_array_mut().unwrap().push(node);
    let length = serde_json::to_vec(&projected).unwrap().len();
    let name = "Nested".to_owned() + &"p".repeat(MAX_WORKFLOW_BYTES - length + extra);
    original["name"] = json!(name);
    projected["name"] = original["name"].clone();
    assert_eq!(
        serde_json::to_vec(&projected).unwrap().len(),
        MAX_WORKFLOW_BYTES + extra
    );
    editable(&serde_json::to_vec(&original).unwrap())
}

#[test]
fn ordinary_text_insert_checks_exact_capacity_even_when_persistence_is_too_deep() {
    for (kind, output, dest) in [
        ("text.trim", "text", "dest"),
        ("text.split", "parts", "parts"),
        ("text.sanitize_filename", "name", "dest"),
    ] {
        let (step, projected) = action(kind, output, dest);
        let command = request(step);
        let mut exact = pad_for_candidate(projected.clone(), 0);
        let saved = exact.to_bytes().unwrap();
        let before = exact.editor().document().clone();
        exact.dispatch_with_diagnostic(command.clone()).unwrap();
        assert_eq!(exact.editor().document().revision(), 1, "{kind}");
        assert_eq!(exact.editor().undo_depth(), 1, "{kind}");
        assert!(
            matches!(exact.to_bytes(), Err(WorkflowError::TooDeep)),
            "{kind}"
        );
        exact.dispatch(Command::Undo).unwrap();
        assert_eq!(exact.editor().document().body(), before.body(), "{kind}");
        assert_eq!(exact.editor().undo_depth(), 0, "{kind}");
        assert_eq!(
            editable(&saved).editor().document().body(),
            before.body(),
            "{kind}"
        );

        let mut overflow = pad_for_candidate(projected, 1);
        let saved = overflow.to_bytes().unwrap();
        let before = overflow.editor().document().clone();
        let history = overflow.editor().history_state();
        let result = overflow.dispatch_with_diagnostic(command);
        // On the quarantined candidate, prove the old behavior before failing.
        if result.is_ok() {
            assert_eq!(overflow.editor().document().revision(), 1, "{kind}");
            assert_eq!(overflow.editor().undo_depth(), 1, "{kind}");
            assert!(
                matches!(overflow.to_bytes(), Err(WorkflowError::TooDeep)),
                "{kind}"
            );
        }
        assert_eq!(result, Err(DraftEditError::WireTooLarge), "{kind}");
        assert_eq!(overflow.editor().document(), &before, "{kind}");
        assert_eq!(overflow.editor().history_state(), history, "{kind}");
        assert_eq!(overflow.editor().undo_depth(), 0, "{kind}");
        assert_eq!(overflow.to_bytes().unwrap(), saved, "{kind}");
    }
}
