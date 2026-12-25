//! Exact metadata, history and prior-fact boundaries for typed If subtree Delete.
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft},
    Branch, BranchStep, Command, EditError, Id, IfV2Condition, InsertionSlot,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn log(id: &str) -> Value {
    json!({
        "kind":"action", "id":id, "label":format!("label {id}"), "disabled":false,
        "action":"system.log","version":1,
        "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"synthetic"}}},
        "outputs":{}
    })
}

fn branch(id: &str, typed: bool, then_body: Vec<Value>, else_body: Vec<Value>) -> Value {
    let mut node = json!({
        "kind":"if","id":id,"label":format!("label {id}"), "disabled":false,
        "condition":{"kind":"literal","value":{"type":"Boolean","value":false}},
        "then":then_body,"else":else_body
    });
    if typed {
        node["version"] = json!(2);
    }
    node
}

fn fixture(body: Vec<Value>, layout: Value) -> Value {
    json!({
        "schema_version":1, "workflow_id":"structure", "name":"Subtree delete",
        "revision":1, "variables":[], "resources":[], "subflows":[],
        "layout":layout, "body":body
    })
}

fn open(input: &Value) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(input).unwrap()).unwrap()
    else {
        panic!("exact inert workflow must open")
    };
    draft
}

fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn delete(revision: u64, scope: Vec<BranchStep>, node: &str) -> Command {
    Command::DeleteIfV2 {
        workflow: id("structure"),
        revision,
        scope,
        node_id: id(node),
    }
}

fn assert_refused(draft: &mut WorkflowDraft, command: Command, expected: EditError) {
    let before = draft.to_bytes().unwrap();
    let state = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    assert_eq!(
        draft.dispatch_with_diagnostic(command),
        Err(DraftEditError::Edit(expected))
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), state);
    assert_eq!(draft.editor().undo_depth(), depth);
}

#[test]
fn delete_typed_if_retires_all_exact_subtree_metadata_and_one_undo_restores_it() {
    let original = fixture(
        vec![
            log("head"),
            branch(
                "target",
                true,
                vec![log("first")],
                vec![branch("nested", false, vec![log("child")], vec![])],
            ),
            log("tail"),
        ],
        json!({
            "positions": {
                "head": {"x":0,"y":1}, "target":{"x":6,"y":7}, "first":{"x":4,"y":5},
                "child":{"x":-6,"y":3}, "tail":{"x":2,"y":13}
            },
            "horizontal_positions": {"nested":{"x":3,"y":8},"first":{"x":4,"y":-2},"tail":{"x":2,"y":4}},
            "groups": [
                {"id":"one","name":"Repeated and interleaved",
                 "members":["first","head","target","first","tail","nested","child","head"]},
                {"id":"two","name":"Empties without deleting this group","members":["child","target","child"]},
                {"id":"three","name":"Untouched","members":["tail","head"]}
            ],
            "orientation":"horizontal","preset":"free"
        }),
    );
    let mut draft = open(&original);
    assert_eq!(wire(&draft), original);
    let origin = draft.editor().history_state();
    draft.dispatch(delete(1, vec![], "target")).unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let mut expected = original.clone();
    expected["revision"] = json!(2);
    expected["body"].as_array_mut().unwrap().remove(1);
    for key in ["positions", "horizontal_positions"] {
        for removed in ["target", "first", "nested", "child"] {
            expected["layout"][key]
                .as_object_mut()
                .unwrap()
                .remove(removed);
        }
    }
    expected["layout"]["groups"][0]["members"] = json!(["head", "tail", "head"]);
    expected["layout"]["groups"][1]["members"] = json!([]);
    assert_eq!(wire(&draft), expected);
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("deletion must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    for removed in ["target", "first", "nested", "child"] {
        assert_eq!(draft.node_label(&id(removed)), None);
    }

    // Reusing a live ID after deletion cannot attach its retired label or
    // layout. Undoing that independent insertion must not consume the ticket.
    let deletion = draft.editor().history_state();
    draft
        .dispatch(Command::InsertIfV2 {
            slot: InsertionSlot {
                workflow: id("structure"),
                revision: 2,
                scope: vec![],
                left: Some(id("head")),
                right: Some(id("tail")),
            },
            node_id: id("target"),
            condition: IfV2Condition::Literal(true),
        })
        .unwrap();
    assert_eq!(draft.node_label(&id("target")), None);
    // "three" holds the steps on both sides of the new one, side by side since
    // the deletion. A step put between them belongs to it, as any new step does.
    let mut between = expected["layout"].clone();
    between["groups"][2]["members"] = json!(["head", "target", "tail"]);
    assert_eq!(draft.layout(), &between);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), deletion);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.editor().history_state(), origin);
    let mut restored = original;
    restored["revision"] = json!(5);
    assert_eq!(wire(&draft), restored);
}

#[test]
fn delete_typed_if_requires_direct_current_scope_and_does_not_convert_legacy_or_action() {
    let mut draft = open(&fixture(
        vec![
            branch(
                "legacy",
                false,
                vec![log("then_leaf")],
                vec![branch("nested", true, vec![log("subtree")], vec![])],
            ),
            log("root_action"),
        ],
        json!({"positions":{}}),
    ));
    let then_scope = vec![BranchStep {
        parent: id("legacy"),
        branch: Branch::Then,
    }];
    let else_scope = vec![BranchStep {
        parent: id("legacy"),
        branch: Branch::Else,
    }];
    for (command, error) in [
        (delete(1, vec![], "legacy"), EditError::InvalidScope),
        (delete(1, vec![], "nested"), EditError::InvalidScope),
        (delete(1, then_scope, "nested"), EditError::InvalidScope),
        (delete(1, vec![], "root_action"), EditError::InvalidScope),
        (
            delete(0, else_scope.clone(), "nested"),
            EditError::StaleRevision {
                expected: 0,
                actual: 1,
            },
        ),
        (
            Command::DeleteIfV2 {
                workflow: id("foreign"),
                revision: 1,
                scope: else_scope.clone(),
                node_id: id("nested"),
            },
            EditError::WrongWorkflow,
        ),
        (
            Command::DeleteAction {
                workflow: id("structure"),
                revision: 1,
                scope: else_scope.clone(),
                node_id: id("nested"),
            },
            EditError::InvalidScope,
        ),
    ] {
        assert_refused(&mut draft, command, error);
    }
    draft.dispatch(delete(1, else_scope, "nested")).unwrap();
    assert!(wire(&draft)["body"][0].get("version").is_none());
    assert_eq!(wire(&draft)["body"][0]["then"], json!([log("then_leaf")]));
    assert_eq!(wire(&draft)["body"][0]["else"], json!([]));
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[test]
fn delete_typed_if_refuses_to_orphan_the_exact_boolean_prior_fact_with_metadata_untouched() {
    let compare = |node| {
        json!({
            "kind":"action","id":node,"action":"text.compare","version":1,
            "inputs":{
                "left":{"kind":"literal","value":{"type":"Text","value":"a"}},
                "right":{"kind":"literal","value":{"type":"Text","value":"b"}},
                "operator":{"kind":"literal","value":{"type":"Text","value":"eq"}}
            },
            "outputs":{"result":"decision"}
        })
    };
    let mut read = branch("dependent", true, vec![], vec![]);
    read["condition"] = json!({"kind":"variable","id":"decision"});
    let mut original = fixture(
        vec![
            branch(
                "writer",
                true,
                vec![compare("left")],
                vec![compare("right")],
            ),
            read,
        ],
        json!({"positions":{"left":{"x":1,"y":2}},
             "groups":[{"id":"linked","name":"Exact owners","members":["dependent","left","right","left"]}]}),
    );
    original["variables"] = json!([
        {"id":"decision","name":"Decision","type":"Boolean","scope":"output"}
    ]);
    let mut draft = open(&original);
    assert_eq!(wire(&draft), original);
    assert_refused(
        &mut draft,
        delete(1, vec![], "writer"),
        EditError::InvalidScope,
    );
    assert_eq!(draft.node_label(&id("writer")), Some("label writer"));
    assert_eq!(draft.layout(), &original["layout"]);
}
