//! Structural leaves are versioned and cannot take a loop from their caller.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Branch, BranchStep, Command, Control, Id, InsertionSlot,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn workflow(body: Value) -> Value {
    json!({"schema_version":1,"workflow_id":"flow","name":"Flow","revision":1,
        "layout":{"positions":{}},"resources":[],"subflows":[],"variables":[],"body":body})
}

fn editable(value: &Value) -> Option<WorkflowDraft> {
    let bytes = serde_json::to_vec(value).unwrap();
    match decode(&bytes).unwrap() {
        OpenedWorkflow::Editable(d) => Some(d),
        OpenedWorkflow::ReadOnly(kept) => {
            assert_eq!(kept.original_bytes(), bytes);
            None
        }
    }
}

#[test]
fn only_closed_control_leaves_in_their_own_scope() {
    let stop = json!({"kind":"stop","id":"finish","version":1,"disabled":false,"label":"Done"});
    let value = workflow(json!([stop]));
    let saved = editable(&value).unwrap().to_bytes().unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&saved).unwrap()["body"],
        value["body"]
    );
    for bad in [
        json!({"version":2}),
        json!({"version":1.0}),
        json!({"version":"1"}),
        json!({"body":[]}),
        json!({"disabled":true}),
        json!({"inputs":{}}),
        json!({"kind":"break"}),
        json!({"kind":"continue"}),
    ] {
        let mut node = stop.clone();
        node.as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        assert!(editable(&workflow(json!([node]))).is_none());
    }
    let mut value = workflow(json!([]));
    value["subflows"] = json!([{"id":"child","name":"Child","variables":[],"layout":{"positions":{}},"body":[stop]}]);
    assert!(editable(&value).is_some());
    value["subflows"][0]["body"][0]["kind"] = json!("continue");
    assert!(editable(&value).is_none());
}

#[test]
fn copy_retargets_the_leaf_and_illegal_moves_leave_history_and_bytes_alone() {
    let mut value = workflow(json!([
        {"kind":"action","id":"split","action":"text.split","version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"a,b"}},
        "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}},"outputs":{"parts":"parts"}},
        {"kind":"for_each","id":"each","items":"parts","item":"word","body":[]}
    ]));
    value["variables"] = json!([{"id":"parts","name":"parts","type":"List","scope":"local"},{"id":"word","name":"word","type":"Text","scope":"local"}]);
    let mut d = editable(&value).unwrap();
    let slot = |inside: bool, revision, left: Option<&str>| InsertionSlot {
        workflow: id("flow"),
        revision,
        scope: if inside {
            vec![BranchStep {
                parent: id("each"),
                branch: Branch::Body,
            }]
        } else {
            vec![]
        },
        left: left.map(id),
        right: None,
    };
    let insert = |slot| Command::InsertControl {
        slot,
        node_id: id("skip"),
        kind: Control::Continue,
    };
    assert!(d.dispatch(insert(slot(false, 1, Some("each")))).is_err());
    d.dispatch(insert(slot(true, 1, None))).unwrap();
    let copy = d.copy_steps(&[], &[id("skip")]).unwrap();
    let paste = |slot| Command::InsertSteps {
        slot,
        steps: Box::new(copy.clone()),
        nodes: vec![(id("skip"), id("second"))],
        locals: vec![],
    };
    let before = d.to_bytes().unwrap();
    let outside = slot(false, 2, Some("each"));
    assert!(d.dispatch(paste(outside.clone())).is_err());
    assert!(d
        .dispatch(Command::MoveSteps {
            slot: outside,
            nodes: vec![id("skip")]
        })
        .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    assert_eq!(d.editor().undo_depth(), 1);
    d.dispatch(paste(slot(true, 2, Some("skip")))).unwrap();
    assert!(d.editor().document().has_step(&id("second")));
    d.dispatch(Command::Undo).unwrap();
    assert!(!d.editor().document().has_step(&id("second")));
    d.redo().unwrap();
    assert!(d.editor().document().has_step(&id("second")));
}
