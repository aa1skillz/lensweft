//! Exact Typed If structural authoring through the persisted Editor transaction. No I/O.
use lensweft_editor::workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft};
use lensweft_editor::{Branch, BranchStep, Command, EditError, Id, InsertionSlot};
use serde_json::{json, Value};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn literal(ty: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}

fn reference(id: &str) -> Value {
    json!({"kind":"variable","id":id})
}

fn if_node(name: &str, condition: Value, then_body: Vec<Value>, else_body: Vec<Value>) -> Value {
    json!({
        "kind":"if","version":2,"id":name,"label":format!("If {name}"),
        "condition":condition,"then":then_body,"else":else_body
    })
}

fn log(name: &str) -> Value {
    json!({
        "kind":"action","action":"system.log","version":1,"id":name,"label":format!("Step {name}"),
        "inputs":{"message":literal("Text",json!("Opaque, không đổi"))},"outputs":{}
    })
}

fn compare(name: &str) -> Value {
    json!({
        "kind":"action","action":"text.compare","version":1,"id":name,
        "inputs":{
            "left":literal("Text",json!("Đơn")),
            "right":literal("Text",json!("đơn")),
            "operator":literal("Text",json!("ne"))
        },
        "outputs":{"result":"flag"}
    })
}

fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("the exact synthetic workflow must be editable")
    };
    draft
}

fn wire(body: Vec<Value>) -> Value {
    json!({
        "schema_version":1,"workflow_id":"move_if","name":"Synthetic structural Move","revision":1,
        "layout":{"positions":{}},"resources":[],"subflows":[],
        "variables":[{"id":"flag","name":"Result flag","type":"Boolean","scope":"local"}],
        "body":body
    })
}

fn draft(wire: &Value) -> WorkflowDraft {
    editable(&serde_json::to_vec(wire).unwrap())
}

fn current(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn slot(
    revision: u64,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    right: Option<&str>,
) -> InsertionSlot {
    InsertionSlot {
        workflow: id("move_if"),
        revision,
        scope,
        left: left.map(id),
        right: right.map(id),
    }
}

fn move_if(name: &str, slot: InsertionSlot) -> Command {
    Command::MoveIfV2 {
        slot,
        node_id: id(name),
    }
}

fn assert_unchanged(draft: &mut WorkflowDraft, command: Command, expected: Result<(), EditError>) {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let undo_depth = draft.editor().undo_depth();
    assert_eq!(
        draft.dispatch_with_diagnostic(command),
        expected.map_err(DraftEditError::Edit)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), undo_depth);
}

#[test]
fn move_typed_if_preserves_subtree_wire_layout_and_one_undo() {
    let gate = if_node(
        "gate",
        literal("Boolean", json!(false)),
        vec![log("on_true")],
        vec![log("on_false")],
    );
    let mut original = wire(vec![log("before"), gate, log("after")]);
    original["layout"] = json!({
        "orientation":"horizontal",
        "positions":{"gate":{"x":2,"y":3},"on_true":{"x":7,"y":11}},
        "horizontal_positions":{"on_false":{"x":-2,"y":5}},
        "groups":[{"id":"visual_group","name":"Preserved group","members":["on_false","gate","on_true"]}]
    });
    let mut draft = draft(&original);
    assert_eq!(current(&draft), original);
    let history = draft.editor().history_state();

    draft
        .dispatch(move_if("gate", slot(1, vec![], Some("after"), None)))
        .unwrap();
    let mut moved = original.clone();
    moved["body"].as_array_mut().unwrap().swap(1, 2);
    moved["revision"] = json!(2);
    assert_eq!(current(&draft), moved);
    assert_eq!(draft.node_label(&id("gate")), Some("If gate"));
    assert_eq!(draft.node_label(&id("on_false")), Some("Step on_false"));
    assert_ne!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
    let bytes = draft.to_bytes().unwrap();
    let reopened = editable(&bytes);
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert_eq!(reopened.editor().document(), draft.editor().document());
    assert!(!reopened.editor().can_undo());

    draft.dispatch(Command::Undo).unwrap();
    original["revision"] = json!(3);
    assert_eq!(current(&draft), original);
    assert_eq!(draft.editor().history_state(), history);
    assert!(!draft.editor().can_undo());
}

#[test]
fn move_typed_if_rejects_wrong_sequence_pins_kind_and_anchors() {
    let gate = if_node(
        "gate",
        literal("Boolean", json!(true)),
        vec![],
        vec![log("inner_else")],
    );
    let mut legacy = if_node(
        "outer",
        literal("Boolean", json!(false)),
        vec![log("first"), gate, log("last")],
        vec![log("other_arm")],
    );
    legacy.as_object_mut().unwrap().remove("version");
    let original = wire(vec![legacy, log("root_peer")]);
    let mut draft = draft(&original);
    let then = vec![BranchStep {
        parent: id("outer"),
        branch: Branch::Then,
    }];
    let other = vec![BranchStep {
        parent: id("outer"),
        branch: Branch::Else,
    }];
    let into_self = vec![
        then[0].clone(),
        BranchStep {
            parent: id("gate"),
            branch: Branch::Else,
        },
    ];
    let mut foreign = slot(1, then.clone(), None, Some("first"));
    foreign.workflow = id("foreign");
    for (node, target, expected) in [
        ("gate", foreign, Err(EditError::WrongWorkflow)),
        (
            "gate",
            slot(0, then.clone(), None, Some("first")),
            Err(EditError::StaleRevision {
                expected: 0,
                actual: 1,
            }),
        ),
        (
            "gate",
            slot(1, other, None, Some("other_arm")),
            Err(EditError::InvalidScope),
        ),
        (
            "gate",
            slot(1, into_self, None, Some("inner_else")),
            Err(EditError::InvalidScope),
        ),
        (
            "gate",
            slot(1, vec![], None, Some("outer")),
            Err(EditError::InvalidScope),
        ),
        (
            "outer",
            slot(1, vec![], Some("root_peer"), None),
            Err(EditError::InvalidScope),
        ),
        (
            "first",
            slot(1, then.clone(), Some("last"), None),
            Err(EditError::InvalidScope),
        ),
        (
            "gate",
            slot(1, then.clone(), Some("first"), Some("last")),
            Err(EditError::InvalidAnchors),
        ),
        (
            "gate",
            slot(1, then.clone(), Some("first"), Some("gate")),
            Ok(()),
        ),
        (
            "gate",
            slot(1, then.clone(), Some("gate"), Some("last")),
            Ok(()),
        ),
    ] {
        assert_unchanged(&mut draft, move_if(node, target), expected);
    }
    assert_unchanged(
        &mut draft,
        Command::MoveAction {
            slot: slot(1, then.clone(), None, Some("first")),
            node_id: id("gate"),
        },
        Err(EditError::InvalidScope),
    );

    draft
        .dispatch(move_if("gate", slot(1, then, None, Some("first"))))
        .unwrap();
    let mut expected = original;
    expected["body"][0]["then"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    expected["revision"] = json!(2);
    assert_eq!(current(&draft), expected);
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[test]
fn move_typed_if_refuses_to_strand_its_own_or_a_later_boolean_fact() {
    let consumer = if_node("consumer", reference("flag"), vec![], vec![]);
    let mut local = draft(&wire(vec![compare("producer"), consumer.clone()]));
    assert_unchanged(
        &mut local,
        move_if("consumer", slot(1, vec![], None, Some("producer"))),
        Err(EditError::InvalidScope),
    );

    let fork = if_node(
        "fork",
        literal("Boolean", json!(false)),
        vec![compare("then_producer")],
        vec![compare("else_producer")],
    );
    let mut downstream = draft(&wire(vec![fork, log("marker"), consumer]));
    assert_unchanged(
        &mut downstream,
        move_if("fork", slot(1, vec![], Some("consumer"), None)),
        Err(EditError::InvalidScope),
    );
    downstream
        .dispatch(move_if(
            "fork",
            slot(1, vec![], Some("marker"), Some("consumer")),
        ))
        .unwrap();
    let body = current(&downstream)["body"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(body, ["marker", "fork", "consumer"]);
    assert_eq!(downstream.editor().undo_depth(), 1);
}
