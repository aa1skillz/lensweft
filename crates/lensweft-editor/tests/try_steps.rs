//! A Try is saved, changed, copied, moved and deleted as one step with its arms.
use lensweft_editor::{
    workflow::{OpenedWorkflow, WorkflowDraft},
    Action, Branch, BranchStep, Command, Id, InsertionSlot, Node, Retry,
};
use serde_json::{json, Value};

fn id(text: &str) -> Id {
    Id::new(text).unwrap()
}

fn wire(body: Value) -> Vec<u8> {
    let document = json!({
        "schema_version": 1, "workflow_id": "flow", "name": "Flow", "revision": 1,
        "layout": {"positions": {}}, "resources": [], "subflows": [], "variables": [],
        "body": body,
    });
    serde_json::to_vec(&document).unwrap()
}

fn open(body: Value) -> Option<WorkflowDraft> {
    match lensweft_editor::workflow::decode(&wire(body)) {
        Ok(OpenedWorkflow::Editable(draft)) => Some(draft),
        _ => None,
    }
}

fn revision(draft: &WorkflowDraft) -> u64 {
    draft.editor().document().revision()
}

/// The gap before this step, or the one at the end.
fn slot(draft: &WorkflowDraft, scope: Vec<BranchStep>, before: Option<&str>) -> InsertionSlot {
    let mut nodes = draft.editor().document().body();
    for step in &scope {
        let parent = nodes.iter().find(|node| node.id() == &step.parent).unwrap();
        nodes = parent.branch(step.branch).unwrap_or_default();
    }
    let at = before.map_or(nodes.len(), |before| {
        let found = nodes.iter().position(|node| node.id().as_str() == before);
        found.unwrap()
    });
    InsertionSlot {
        workflow: id("flow"),
        revision: revision(draft),
        scope,
        left: at.checked_sub(1).map(|at| nodes[at].id().clone()),
        right: nodes.get(at).map(|node| node.id().clone()),
    }
}

fn arm(parent: &str, branch: Branch) -> Vec<BranchStep> {
    let parent = id(parent);
    vec![BranchStep { parent, branch }]
}

fn log(node: &str) -> Value {
    json!({"id":node,"kind":"action","action":"system.log","version":1,
        "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":node}}},"outputs":{}})
}

fn tried(attempts: u64, wait: u64) -> Value {
    json!([{"id":"try","kind":"try","version":1,"attempts":attempts,"wait_seconds":wait,
        "body":[log("one")],"catch":[log("two")]}])
}

#[test]
fn it_is_saved_with_its_numbers_and_refused_with_others() {
    let mut draft = open(tried(3, 10)).unwrap();
    let Node::Try { retry, .. } = &draft.editor().document().body()[0] else {
        panic!("a Try")
    };
    assert_eq!((retry.attempts(), retry.wait_seconds()), (3, 10));
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(saved["body"], tried(3, 10));
    for (attempts, wait) in [(0, 0), (6, 0), (2, 61), (1, 5), (300, 0)] {
        assert!(open(tried(attempts, wait)).is_none(), "{attempts} {wait}");
    }
    let other = |version| {
        let mut body = tried(1, 0);
        body[0]["version"] = version;
        open(body)
    };
    assert!(other(json!(2)).is_none());

    let command = |draft: &WorkflowDraft, retry| Command::SetTryRetry {
        workflow: id("flow"),
        revision: revision(draft),
        node_id: id("try"),
        retry,
    };
    let once = command(&draft, Retry::ONCE);
    draft.dispatch(once).unwrap();
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(saved["body"], tried(1, 0));
    draft.dispatch(Command::Undo).unwrap();
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(saved["body"], tried(3, 10));
}

#[test]
fn it_is_added_filled_copied_moved_and_deleted_with_one_undo_each() {
    let mut draft = open(json!([log("first")])).unwrap();
    let start = draft.editor().document().body().to_vec();
    type Step = Box<dyn Fn(&WorkflowDraft) -> Command>;
    let steps: Vec<Step> = vec![
        Box::new(|draft| Command::InsertTry {
            slot: slot(draft, vec![], None),
            node_id: id("try"),
            retry: Retry::new(2, 1).unwrap(),
        }),
        Box::new(|draft| Command::InsertAction {
            slot: slot(draft, arm("try", Branch::Try), None),
            node_id: id("inside"),
            action: Action::Log {
                message: "a".into(),
            },
        }),
        Box::new(|draft| Command::InsertAction {
            slot: slot(draft, arm("try", Branch::Catch), None),
            node_id: id("caught"),
            action: Action::Log {
                message: "b".into(),
            },
        }),
        // One more in the catch of the first.
        Box::new(|draft| Command::InsertTry {
            slot: slot(draft, arm("try", Branch::Catch), None),
            node_id: id("inner"),
            retry: Retry::ONCE,
        }),
        Box::new(|draft| Command::DuplicateTry {
            slot: slot(draft, vec![], None),
            node_id: id("try"),
            nodes: ["try", "inside", "caught", "inner"]
                .map(|old| (id(old), id(&format!("{old}2"))))
                .to_vec(),
            items: vec![],
        }),
        Box::new(|draft| Command::MoveTry {
            slot: slot(draft, vec![], Some("first")),
            node_id: id("try2"),
        }),
        Box::new(|draft| Command::DeleteTry {
            workflow: id("flow"),
            revision: revision(draft),
            scope: vec![],
            node_id: id("try"),
        }),
    ];
    let mut before = vec![start];
    for step in &steps {
        let command = step(&draft);
        draft.dispatch(command).unwrap();
        before.push(draft.editor().document().body().to_vec());
        draft.to_bytes().unwrap();
    }
    let last = before.pop().unwrap();
    let ids: Vec<_> = last.iter().map(|node| node.id().as_str()).collect();
    assert_eq!(ids, ["try2", "first"]);
    let arms: Vec<_> = last[0]
        .arms()
        .map(|(branch, nodes)| (branch, nodes.len()))
        .collect();
    assert_eq!(arms, [(Branch::Try, 1), (Branch::Catch, 2)]);
    for body in before.iter().rev() {
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().document().body(), body);
    }
    // There is no Then in a Try, and no Catch in a loop or an If.
    let wrong = Command::InsertTry {
        slot: slot(&draft, arm("first", Branch::Catch), None),
        node_id: id("x"),
        retry: Retry::ONCE,
    };
    assert!(draft.dispatch(wrong).is_err());
}

#[test]
fn tries_inside_each_other_stay_within_what_can_be_saved() {
    let mut body = json!([log("last")]);
    for level in 0..lensweft_editor::MAX_CONTROL_DEPTH {
        let node = format!("t{level}");
        body = json!([{"id":node,"kind":"try","version":1,"attempts":1,"wait_seconds":0,
            "body":[],"catch":body}]);
        match open(body.clone()) {
            Some(draft) => assert!(draft.to_bytes().is_ok(), "{level}"),
            None => assert!(level > 20, "{level}"),
        }
    }
}
