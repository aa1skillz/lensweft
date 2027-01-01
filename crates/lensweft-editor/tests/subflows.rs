//! A subflow is saved in the workflow that calls it, and opened only when every
//! call fits what goes in and comes out.
use std::collections::BTreeMap;

use lensweft_editor::{
    workflow::{OpenedWorkflow, WorkflowDraft},
    Branch, BranchStep, Command, EditError, Id, IfV2Target, Input, InsertionSlot, Node, Scalar,
    Scope, Subflow, Variable,
};
use serde_json::{json, Value};

fn id(text: &str) -> Id {
    Id::new(text).unwrap()
}

fn var(id: &str, ty: &str, scope: &str) -> Value {
    json!({"id": id, "name": id, "type": ty, "scope": scope})
}

fn text(value: &str) -> Value {
    json!({"kind": "literal", "value": {"type": "Text", "value": value}})
}

fn from(id: &str) -> Value {
    json!({"kind": "variable", "id": id})
}

fn trim(node: &str, source: Value, to: &str) -> Value {
    json!({"id": node, "kind": "action", "action": "text.trim", "version": 1,
        "inputs": {"text": source}, "outputs": {"text": to}})
}

fn call(node: &str, subflow: &str, inputs: Value, outputs: Value) -> Value {
    json!({"id": node, "kind": "call", "version": 1, "subflow": subflow,
        "inputs": inputs, "outputs": outputs})
}

/// Gives back its text without the spaces around it.
fn tidy() -> Value {
    json!({"id": "tidy", "name": "Tidy a name", "layout": {"positions": {}},
        "variables": [var("tidy-in", "Text", "input"), var("tidy-out", "Text", "output")],
        "body": [trim("tidy-trim", from("tidy-in"), "tidy-out")]})
}

fn flow(subflows: Value, variables: Value, body: Value) -> Value {
    json!({"schema_version": 1, "workflow_id": "flow", "name": "Flow", "revision": 1,
        "layout": {"positions": {}}, "resources": [], "subflows": subflows,
        "variables": variables, "body": body})
}

fn good() -> Value {
    flow(
        json!([tidy()]),
        json!([var("name", "Text", "local"), var("again", "Text", "local")]),
        json!([
            call(
                "call",
                "tidy",
                json!({"tidy-in": text(" An ")}),
                json!({"tidy-out": "name"})
            ),
            trim("after", from("name"), "again"),
        ]),
    )
}

fn open(document: &Value) -> Option<WorkflowDraft> {
    let bytes = serde_json::to_vec(document).unwrap();
    match lensweft_editor::workflow::decode(&bytes) {
        Ok(OpenedWorkflow::Editable(draft)) => Some(draft),
        _ => None,
    }
}

#[test]
fn it_is_saved_as_it_was_opened() {
    let mut document = good();
    document["subflows"][0]["layout"] =
        json!({"positions": {"tidy-trim": {"x": 1, "y": 2}}, "orientation": "horizontal"});
    document["subflows"][0]["body"][0]["label"] = json!("Take the spaces away");
    document["body"][0]["label"] = json!("Tidy it");
    let draft = open(&document).unwrap();
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(saved, document);

    let flow = draft.editor().document();
    let subflow = flow.subflow(&id("tidy")).unwrap();
    assert_eq!(subflow.name, "Tidy a name");
    assert_eq!(subflow.document.body().len(), 1);
    let [signature] = flow.callable() else {
        panic!("one subflow")
    };
    assert_eq!(signature.inputs()[0].id, id("tidy-in"));
    let outputs: Vec<_> = signature.outputs().map(|one| one.ty).collect();
    assert_eq!(outputs, [Scalar::Text]);
    assert!(matches!(&flow.body()[0], Node::Call { subflow, .. } if subflow == &id("tidy")));
    assert!(flow.body()[0].arms().next().is_none());
}

#[test]
fn every_kind_of_value_goes_in() {
    let kinds = [
        ("Text", json!("a")),
        ("Boolean", json!(true)),
        ("Integer", json!(-7)),
        ("Date", json!("2026-12-25")),
        ("FilePath", json!("C:\\orders.csv")),
        ("FolderPath", json!("C:\\orders")),
    ];
    for (kind, value) in &kinds {
        let mut subflow = tidy();
        subflow["variables"] = json!([var("in", kind, "input")]);
        subflow["body"] = json!([]);
        let given = json!({"kind": "literal", "value": {"type": kind, "value": value}});
        let body = json!([call("call", "tidy", json!({"in": given}), json!({}))]);
        let document = flow(json!([subflow]), json!([]), body);
        let draft = open(&document).unwrap_or_else(|| panic!("{kind}"));
        let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(saved, document);
        for (other, value) in kinds.iter().filter(|(other, _)| other != kind) {
            let mut document = document.clone();
            document["body"][0]["inputs"]["in"]["value"] = json!({"type": other, "value": value});
            assert!(open(&document).is_none(), "{other} for {kind}");
        }
    }
}

#[test]
fn a_call_that_does_not_fit_is_not_opened_for_editing() {
    let broken = |change: &dyn Fn(&mut Value)| {
        let mut document = good();
        change(&mut document);
        open(&document).is_none()
    };
    assert!(!broken(&|_| ()));
    assert!(broken(&|d| d["body"][0]["subflow"] = json!("other")));
    assert!(broken(&|d| d["body"][0]["version"] = json!(2)));
    // What has no value yet is a gap for the form to show, not a broken file.
    assert!(!broken(&|d| d["body"][0]["inputs"] = json!({})));
    assert!(broken(&|d| d["body"][0]["inputs"]["more"] = text("a")));
    assert!(broken(
        &|d| d["body"][0]["outputs"] = json!({"tidy-in": "name"})
    ));
    assert!(broken(&|d| d["variables"][0]["type"] = json!("Date")));
    assert!(broken(&|d| d["variables"][0]["scope"] = json!("input")));
    // Neither side sees the variables of the other.
    assert!(broken(
        &|d| d["body"][1]["inputs"]["text"] = from("tidy-out")
    ));
    assert!(broken(
        &|d| d["subflows"][0]["body"][0]["inputs"]["text"] = from("name")
    ));
    // IDs are unique in the whole file.
    assert!(broken(
        &|d| d["subflows"][0]["body"][0]["id"] = json!("after")
    ));
    assert!(broken(&|d| d["subflows"][0]["id"] = json!("flow")));
    assert!(broken(&|d| {
        let subflow = d["subflows"][0].clone();
        d["subflows"].as_array_mut().unwrap().push(subflow);
    }));
    assert!(broken(&|d| {
        d["subflows"][0]["variables"][0]["id"] = json!("again");
        d["subflows"][0]["body"][0]["inputs"]["text"] = from("again");
        d["body"][0]["inputs"] = json!({"again": text("a")});
    }));
}

#[test]
fn a_value_that_not_every_way_makes_cannot_be_read_after_the_call() {
    let choice = |other: Value| {
        let mut document = good();
        document["subflows"][0]["body"] = json!([{"id": "if", "kind": "if", "version": 2,
            "condition": {"kind": "literal", "value": {"type": "Boolean", "value": true}},
            "then": [trim("one", from("tidy-in"), "tidy-out")], "else": other}]);
        document
    };
    assert!(open(&choice(json!([]))).is_none());
    // The subflow has an output on every path that returns to the caller.
    let stopping = choice(json!([{"kind":"stop","version":1,"id":"finish"}]));
    assert!(open(&stopping).is_some());
    let both = choice(json!([trim("two", text("b"), "tidy-out")]));
    assert!(open(&both).is_some());
    // Without a step that reads it there is nothing to refuse.
    let mut unread = choice(json!([]));
    unread["body"].as_array_mut().unwrap().pop();
    assert!(open(&unread).is_some());

    // And a value has to be there before it goes in.
    let mut early = good();
    early["body"][0]["inputs"]["tidy-in"] = from("again");
    assert!(open(&early).is_none());
}

#[test]
fn a_boolean_that_comes_out_can_decide_an_if() {
    let ask = json!({"id": "ask", "name": "Is it there?", "layout": {"positions": {}},
        "variables": [var("path", "FilePath", "input"), var("there", "Boolean", "output")],
        "body": [{"id": "exists", "kind": "action", "action": "file.exists", "version": 1,
            "inputs": {"path": from("path")}, "outputs": {"exists": "there"}}]});
    let path = json!({"kind": "literal", "value": {"type": "FilePath", "value": "C:\\a.csv"}});
    let decide = json!({"id": "if", "kind": "if", "version": 2,
        "condition": from("found"), "then": [], "else": []});
    let ways = [json!({"there": "found"}), json!({})];
    let [bound, unbound] = ways.map(|outputs| {
        let called = call("call", "ask", json!({"path": path}), outputs);
        let variables = json!([var("found", "Boolean", "local")]);
        open(&flow(json!([ask]), variables, json!([called, decide])))
    });
    assert!(unbound.is_none());
    let draft = bound.unwrap();
    let slot = InsertionSlot {
        workflow: id("flow"),
        revision: 1,
        scope: vec![],
        left: Some(id("if")),
        right: None,
    };
    let sources = draft.editor().if_v2_sources(IfV2Target::Insert(&slot));
    assert!(sources.unwrap().contains(&&id("found")));
}

#[test]
fn a_subflow_calls_only_one_that_stands_before_it() {
    let shout = |inner: &str| {
        json!({"id": "shout", "name": "Shout", "layout": {"positions": {}},
            "variables": [var("shout-out", "Text", "output")],
            "body": [call("inner", inner, json!({"tidy-in": text("a")}),
                json!({"tidy-out": "shout-out"}))]})
    };
    let document = |subflows: Value| {
        let body = json!([call(
            "call",
            "shout",
            json!({}),
            json!({"shout-out": "name"})
        )]);
        flow(subflows, json!([var("name", "Text", "local")]), body)
    };
    let nested = document(json!([tidy(), shout("tidy")]));
    let draft = open(&nested).unwrap();
    let saved: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(saved, nested);
    // The other order, itself, and the workflow around it.
    assert!(open(&document(json!([shout("tidy"), tidy()]))).is_none());
    for inner in ["shout", "flow"] {
        assert!(open(&document(json!([tidy(), shout(inner)]))).is_none());
    }
}

#[test]
fn changing_a_mapped_input_type_with_the_same_id_is_rejected_atomically() {
    let mut parent = open(&good()).unwrap();
    let before = parent.to_bytes().unwrap();

    let mut changed = tidy();
    changed["variables"][0]["type"] = json!("Integer");
    changed["body"] = json!([]);
    let standalone = flow(json!([changed]), json!([]), json!([]));
    let child = open(&standalone)
        .unwrap()
        .open_subflow(&id("tidy"))
        .unwrap();

    assert_eq!(
        parent.dispatch(Command::SetSubflows {
            workflow: id("flow"),
            revision: 1,
            subflows: vec![child.as_subflow()],
        }),
        Err(lensweft_editor::EditError::InvalidBinding)
    );
    assert_eq!(parent.to_bytes().unwrap(), before);
}

#[test]
fn deleting_a_target_port_rejects_a_mapping_kept_by_a_sibling_call() {
    let shout = json!({"id": "shout", "name": "Shout", "layout": {"positions": {}},
        "variables": [var("shout-out", "Text", "output")],
        "body": [call("inner", "tidy", json!({"tidy-in": text("a")}),
            json!({"tidy-out": "shout-out"}))]});
    let parent_value = flow(
        json!([tidy(), shout]),
        json!([var("name", "Text", "local")]),
        json!([call(
            "call",
            "shout",
            json!({}),
            json!({"shout-out": "name"})
        )]),
    );
    let mut parent = open(&parent_value).unwrap();
    let mut changed_target = tidy();
    changed_target["variables"] = json!([var("tidy-out", "Text", "output")]);
    changed_target["body"] = json!([]);
    let target = open(&flow(json!([changed_target]), json!([]), json!([])))
        .unwrap()
        .open_subflow(&id("tidy"))
        .unwrap();
    let sibling = parent.open_subflow(&id("shout")).unwrap();
    let before = parent.to_bytes().unwrap();

    assert_eq!(
        parent.dispatch(Command::SetSubflows {
            workflow: id("flow"),
            revision: 1,
            subflows: vec![target.as_subflow(), sibling.as_subflow()],
        }),
        Err(lensweft_editor::EditError::InvalidBinding)
    );
    assert_eq!(parent.to_bytes().unwrap(), before);
}

#[test]
fn a_workflow_has_a_most_of_subflows() {
    let many = |count: usize| {
        let subflows = (0..count).map(|at| {
            json!({"id": format!("sub-{at}"), "name": "Sub", "layout": {"positions": {}},
                "variables": [], "body": []})
        });
        open(&flow(subflows.collect(), json!([]), json!([])))
    };
    assert!(many(lensweft_editor::MAX_SUBFLOWS).is_some());
    assert!(many(lensweft_editor::MAX_SUBFLOWS + 1).is_none());
}

/// The gap after the step `left`, or the first one.
fn after(draft: &WorkflowDraft, left: Option<&str>) -> InsertionSlot {
    let document = draft.editor().document();
    let body = document.body();
    let at = left.map_or(0, |left| {
        1 + body.iter().position(|one| one.id() == &id(left)).unwrap()
    });
    InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: vec![],
        left: left.map(id),
        right: body.get(at).map(|node| node.id().clone()),
    }
}

fn saved(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

/// The same workflow, without the number that goes up with each edit.
fn content(draft: &WorkflowDraft) -> Value {
    let mut saved = saved(draft);
    saved.as_object_mut().unwrap().remove("revision");
    saved
}

fn set(draft: &mut WorkflowDraft, subflows: Vec<Subflow>) -> Result<(), EditError> {
    let document = draft.editor().document();
    let (workflow, revision) = (document.id().clone(), document.revision());
    draft.dispatch(Command::SetSubflows {
        workflow,
        revision,
        subflows,
    })
}

#[test]
fn a_call_is_added_changed_moved_and_taken_away() {
    let mut document = good();
    document["body"].as_array_mut().unwrap().remove(1);
    let mut draft = open(&document).unwrap();
    let before = content(&draft);
    let insert = |draft: &WorkflowDraft, node: &str, outputs| Command::InsertCall {
        slot: after(draft, Some("call")),
        node_id: id(node),
        subflow: id("tidy"),
        inputs: [].into(),
        outputs,
    };
    // An ID that a step of the subflow has already.
    let taken = insert(&draft, "tidy-trim", [].into());
    assert_eq!(
        draft.dispatch(taken),
        Err(EditError::DuplicateNode(id("tidy-trim")))
    );
    let wrong = insert(&draft, "second", [(id("tidy-in"), id("again"))].into());
    assert!(draft.dispatch(wrong).is_err());
    assert_eq!(content(&draft), before);

    let command = insert(&draft, "second", [(id("tidy-out"), id("again"))].into());
    draft.dispatch(command).unwrap();
    // Without its value it is saved and opened again.
    let gap = saved(&draft);
    assert_eq!(gap["body"][1]["inputs"], json!({}));
    assert_eq!(saved(&open(&gap).unwrap()), gap);

    let set_call = |draft: &WorkflowDraft, node: &str, source: &str| Command::SetCall {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        node_id: id(node),
        inputs: [(id("tidy-in"), Input::Variable(id(source)))].into(),
        outputs: [(id("tidy-out"), id("again"))].into(),
    };
    // Its own result is not there before it has run.
    let early = set_call(&draft, "second", "again");
    assert!(draft.dispatch(early).is_err());
    assert_eq!(saved(&draft), gap);
    let command = set_call(&draft, "second", "name");
    draft.dispatch(command).unwrap();
    let filled = content(&draft);
    assert_eq!(filled["body"][1]["inputs"]["tidy-in"], from("name"));
    // The step that makes the value cannot go away or behind it.
    let mut slot = after(&draft, Some("second"));
    slot.right = None;
    let node_id = id("call");
    let move_away = Command::MoveAction { slot, node_id };
    assert!(draft.dispatch(move_away).is_err());
    let delete = |draft: &WorkflowDraft, node: &str| Command::DeleteAction {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        scope: vec![],
        node_id: id(node),
    };
    let command = delete(&draft, "call");
    assert!(draft.dispatch(command).is_err());
    let command = delete(&draft, "second");
    draft.dispatch(command).unwrap();
    assert_eq!(content(&draft), before);

    // Each edit is one step back, and one step forward again.
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), filled);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft)["body"], gap["body"]);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), before);
    draft.redo().unwrap();
    draft.redo().unwrap();
    assert_eq!(content(&draft), filled);
}

#[test]
fn set_call_keeps_explicit_literals_over_workflow_input_defaults() {
    let mut subflow = tidy();
    subflow["variables"] = json!([
        var("call-enabled", "Boolean", "input"),
        var("call-count", "Integer", "input"),
        var("call-empty", "Text", "input"),
        var("call-message", "Text", "input"),
    ]);
    subflow["body"] = json!([]);
    let mut enabled = var("enabled", "Boolean", "input");
    enabled["default"] = json!({"type": "Boolean", "value": true});
    let mut count = var("count", "Integer", "input");
    count["default"] = json!({"type": "Integer", "value": 7});
    let mut message = var("message", "Text", "input");
    message["default"] = json!({"type": "Text", "value": "Default message"});
    let document = flow(
        json!([subflow]),
        json!([enabled, count, message]),
        json!([call(
            "call",
            "tidy",
            json!({
                "call-enabled": from("enabled"),
                "call-count": from("count"),
                "call-empty": from("message"),
                "call-message": from("message"),
            }),
            json!({}),
        )]),
    );
    let mut draft = open(&document).unwrap();
    let before = content(&draft);
    let set_call = |draft: &WorkflowDraft, inputs| Command::SetCall {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        node_id: id("call"),
        inputs,
        outputs: [].into(),
    };
    let literals = BTreeMap::from([
        (id("call-enabled"), Input::Boolean(false)),
        (id("call-count"), Input::Integer(0)),
        (id("call-empty"), Input::Text(String::new())),
        (id("call-message"), Input::Text("{{message}}".into())),
    ]);
    let command = set_call(&draft, literals.clone());
    draft.dispatch(command).unwrap();

    let applied = draft.to_bytes().unwrap();
    let mut wrong = literals.clone();
    wrong.insert(id("call-count"), Input::Text("0".into()));
    let command = set_call(&draft, wrong);
    assert_eq!(draft.dispatch(command), Err(EditError::InvalidBinding));
    assert_eq!(draft.to_bytes().unwrap(), applied);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("call.lwflow");
    draft.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = lensweft_editor::workflow::open(&path).unwrap() else {
        panic!("the saved Call must reopen for editing");
    };
    let [Node::Call { inputs, .. }] = reopened.editor().document().body() else {
        panic!("expected one Call");
    };
    assert_eq!(inputs, &literals);
    let mut expected = document;
    expected["revision"] = json!(2);
    expected["body"][0]["inputs"] = json!({
        "call-enabled": {"kind": "literal", "value": {"type": "Boolean", "value": false}},
        "call-count": {"kind": "literal", "value": {"type": "Integer", "value": 0}},
        "call-empty": text(""),
        "call-message": text("{{message}}"),
    });
    let wire: Value = serde_json::from_slice(reopened.source_bytes().unwrap()).unwrap();
    assert_eq!(wire, expected);

    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), before);
    assert_eq!(draft.dispatch(Command::Undo), Err(EditError::NothingToUndo));
}

#[test]
fn saved_call_sources_use_typed_ids_available_before_the_call() {
    let mut document = good();
    document["variables"] = json!([
        var("input", "Text", "input"),
        {"id": "prior", "name": "input", "type": "Text", "scope": "local"},
        var("wrong-type", "Boolean", "input"),
        var("branch-only", "Text", "local"),
        var("own-result", "Text", "local"),
        var("later", "Text", "local"),
    ]);
    document["body"] = json!([
        trim("first", from("input"), "prior"),
        {"id": "try", "kind": "try", "version": 1, "attempts": 1,
            "wait_seconds": 0, "body": [trim("in-try", from("input"), "branch-only")],
            "catch": []},
        call("call", "tidy", json!({}), json!({"tidy-out": "own-result"})),
        trim("after", from("input"), "later"),
    ]);
    let draft = open(&document).unwrap();
    let sources = draft
        .editor()
        .saved_call_sources(&id("flow"), 1, &id("call"))
        .unwrap();
    assert_eq!(
        sources.iter().map(|var| &var.id).collect::<Vec<_>>(),
        [&id("input"), &id("prior")]
    );
    assert!(draft
        .editor()
        .saved_call_sources(&id("flow"), 0, &id("call"))
        .is_err());
    assert!(draft
        .editor()
        .saved_call_sources(&id("flow"), 1, &id("first"))
        .is_err());
}

#[test]
fn a_try_with_a_call_is_copied() {
    let mut document = good();
    let body = document["body"].take();
    document["body"] = json!([{"id": "try", "kind": "try", "version": 1, "attempts": 1,
        "wait_seconds": 0, "body": body, "catch": []}]);
    let mut draft = open(&document).unwrap();
    let copy = |draft: &WorkflowDraft, call: &str| {
        let copies = [("try", "try-2"), ("call", call), ("after", "after-2")];
        Command::DuplicateTry {
            slot: after(draft, Some("try")),
            node_id: id("try"),
            nodes: copies.map(|(from, to)| (id(from), id(to))).into(),
            items: vec![],
        }
    };
    // A step of the subflow has this ID: the file could not be opened again.
    let taken = copy(&draft, "tidy-trim");
    assert_eq!(
        draft.dispatch(taken),
        Err(EditError::DuplicateNode(id("tidy-trim")))
    );
    let command = copy(&draft, "call-2");
    draft.dispatch(command).unwrap();
    let copy = &saved(&draft)["body"][1]["body"];
    assert_eq!(copy[0]["id"], "call-2");
    assert_eq!(copy[0]["inputs"], document["body"][0]["body"][0]["inputs"]);
    let slot = InsertionSlot {
        scope: vec![BranchStep {
            parent: id("try"),
            branch: Branch::Catch,
        }],
        right: None,
        ..after(&draft, None)
    };
    let command = Command::InsertCall {
        slot,
        node_id: id("late"),
        subflow: id("tidy"),
        inputs: [].into(),
        outputs: [].into(),
    };
    draft.dispatch(command).unwrap();
    assert_eq!(saved(&draft)["body"][0]["catch"][0]["id"], "late");
}

#[test]
fn a_subflow_is_changed_in_its_own_draft() {
    let mut document = good();
    document["subflows"][0]["layout"]["orientation"] = json!("horizontal");
    document["subflows"][0]["body"][0]["label"] = json!("Take the spaces away");
    let mut draft = open(&document).unwrap();
    let before = content(&draft);
    let inner = draft.open_subflow(&id("tidy")).unwrap();
    assert!(draft.open_subflow(&id("other")).is_none());
    assert_eq!(inner.name(), "Tidy a name");
    assert_eq!(
        inner.node_label(&id("tidy-trim")),
        Some("Take the spaces away")
    );
    assert!(inner.path().is_none());

    // The same again is no edit.
    let revision = draft.editor().document().revision();
    set(&mut draft, vec![inner.as_subflow()]).unwrap();
    assert_eq!(draft.editor().document().revision(), revision);

    let mut inner = inner;
    let command = Command::DeclareWorkflowOutput {
        workflow: id("tidy"),
        revision: inner.editor().document().revision(),
        variable: Variable {
            id: id("length"),
            name: "Length".into(),
            ty: Scalar::Integer,
            scope: Scope::Output,
        },
    };
    inner.dispatch(command).unwrap();
    set(&mut draft, vec![inner.as_subflow()]).unwrap();
    let signature = &draft.editor().document().callable()[0];
    assert_eq!(signature.outputs().count(), 2);
    let changed = saved(&draft);
    assert_eq!(changed["body"], document["body"]);
    assert_eq!(
        changed["subflows"][0]["layout"]["orientation"],
        "horizontal"
    );
    assert_eq!(saved(&open(&changed).unwrap()), changed);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), before);
    draft.redo().unwrap();
    assert_eq!(content(&draft)["subflows"], changed["subflows"]);
}

#[test]
fn a_call_rejects_when_its_subflow_loses_mapped_ports() {
    let mut document = good();
    document["body"].as_array_mut().unwrap().remove(1);
    let mut draft = open(&document).unwrap();
    let before = content(&draft);
    let other = json!({"id": "tidy", "name": "Tidy", "layout": {"positions": {}},
        "variables": [var("day", "Date", "input")], "body": []});
    let source = open(&flow(json!([other]), json!([]), json!([]))).unwrap();
    let other = source.editor().document().subflows().to_vec();
    assert_eq!(
        set(&mut draft, other.clone()),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(content(&draft), before);

    // Not when a later step reads the result.
    let mut draft = open(&good()).unwrap();
    assert!(set(&mut draft, other).is_err());
    assert_eq!(saved(&draft), good());
}

#[test]
fn a_subflow_in_use_stays_and_none_comes_back_to_itself() {
    let mut draft = open(&good()).unwrap();
    let call = id("call");
    assert_eq!(
        set(&mut draft, vec![]),
        Err(EditError::SubflowInUse { call })
    );
    assert_eq!(saved(&draft), good());

    // Two new ones, where the first calls the second: they are put in order.
    let new = |name: &str| Subflow::new(id(name), name.to_uppercase()).unwrap();
    let tidy = draft.open_subflow(&id("tidy")).unwrap().as_subflow();
    set(&mut draft, vec![new("one"), new("two"), tidy]).unwrap();
    let calling = |draft: &WorkflowDraft, from: &str, to: &str| {
        let mut inner = draft.open_subflow(&id(from)).unwrap();
        let command = Command::InsertCall {
            slot: after(&inner, None),
            node_id: id(&format!("{from}-{to}")),
            subflow: id(to),
            inputs: [].into(),
            outputs: [].into(),
        };
        inner.dispatch(command).map(|()| inner.as_subflow())
    };
    let changed = |draft: &WorkflowDraft, new: Subflow| {
        let mut all = draft.editor().document().subflows().to_vec();
        let place = |one: &Subflow| one.document.id() == new.document.id();
        let place = all.iter().position(place).unwrap();
        all[place] = new;
        all
    };
    let one = calling(&draft, "one", "two").unwrap();
    let all = changed(&draft, one);
    let two = calling(&draft, "two", "one").unwrap();
    set(&mut draft, all.clone()).unwrap();
    let order = |draft: &WorkflowDraft| -> Vec<_> {
        let subflows = draft.editor().document().subflows().iter();
        subflows.map(|one| one.document.id().clone()).collect()
    };
    assert_eq!(order(&draft), ["two", "one", "tidy"].map(id));
    assert_eq!(saved(&open(&saved(&draft)).unwrap()), saved(&draft));

    // Now "two" is not offered "one", and an old draft of it is refused.
    assert!(calling(&draft, "two", "one").is_err());
    assert!(calling(&draft, "two", "two").is_err());
    let all = changed(&draft, two);
    assert_eq!(set(&mut draft, all), Err(EditError::SubflowCycle));
    // An ID is taken in the whole file.
    let mut all = draft.editor().document().subflows().to_vec();
    all.push(new("tidy"));
    assert!(set(&mut draft, all).is_err());
    assert!(draft.editor().document().uses_id(&id("tidy-trim")));
    assert!(!draft.editor().document().uses_id(&id("free")));
}

#[test]
fn a_call_does_not_write_the_item_of_a_loop() {
    let mut document = good();
    document["variables"] = json!([
        var("names", "List", "local"),
        var("name", "Text", "local"),
        var("item", "Text", "local")
    ]);
    let split = json!({"id": "split", "kind": "action", "action": "text.split", "version": 1,
        "inputs": {"text": text("a,b"), "delimiter": text(",")}, "outputs": {"parts": "names"}});
    let each = json!({"id": "each", "kind": "for_each", "items": "names",
        "item": "item", "body": []});
    let last = |to: &str| {
        let inputs = json!({"tidy-in": text("a")});
        call("call", "tidy", inputs, json!({"tidy-out": to}))
    };
    document["body"] = json!([split, each, last("name")]);
    let mut draft = open(&document).unwrap();
    let command = Command::SetCall {
        workflow: id("flow"),
        revision: 1,
        node_id: id("call"),
        inputs: [].into(),
        outputs: [(id("tidy-out"), id("item"))].into(),
    };
    assert!(draft.dispatch(command).is_err());
    assert_eq!(saved(&draft), document);
    document["body"][2] = last("item");
    assert!(open(&document).is_none());
}

#[test]
fn a_number_in_a_subflow_that_cannot_be_kept_is_not_opened_for_editing() {
    let extract = |number: &str| {
        let step = json!({"id": "extract", "kind": "action", "action": "data.extract_json",
            "version": 1, "inputs": {
                "value": {"kind": "literal", "value": {"type": "JSON", "value": "NUMBER"}},
                "path": text("/a")}, "outputs": {"value": "found"}});
        let subflow = |body: Value| {
            json!({"id": "tidy", "name": "Tidy", "layout": {"positions": {}},
                "variables": [var("found", "JSON", "local")], "body": body})
        };
        let tried = json!({"id": "try", "kind": "try", "version": 1, "attempts": 1,
            "wait_seconds": 0, "body": [], "catch": [step.clone()]});
        [json!([step]), json!([tried])].map(|body| {
            let document = flow(json!([subflow(body)]), json!([]), json!([]));
            let wire = document.to_string().replace("\"NUMBER\"", number);
            matches!(
                lensweft_editor::workflow::decode(wire.as_bytes()),
                Ok(OpenedWorkflow::Editable(_))
            )
        })
    };
    assert_eq!(extract("{\"a\":1000}"), [true, true]);
    assert_eq!(extract("{\"a\":1E3}"), [false, false]);
}

#[test]
fn a_jump_carries_revocations_before_it_but_never_a_write_after_it() {
    // A call that returns no value removes its destination. The final write
    // in the body would restore that value only if it could be reached.
    let mut doc = good();
    doc["subflows"][0]["body"] = json!([]);
    doc["variables"]
        .as_array_mut()
        .unwrap()
        .extend([var("parts", "List", "local"), var("word", "Text", "local")]);
    let split = json!({"id":"split","kind":"action","action":"text.split","version":1,
        "inputs":{"text":text("a,b"),"delimiter":text(",")},"outputs":{"parts":"parts"}});
    let before = trim("before", text("a"), "name");
    let revoke = doc["body"][0].clone();
    let restore = trim("restore", text("b"), "name");
    let read = doc["body"][1].clone();
    for kind in ["break", "continue", "stop"] {
        let jump = json!({"id":"jump","kind":kind,"version":1});
        let each = json!({"id":"each","kind":"for_each","items":"parts","item":"word","body":[revoke,jump,restore]});
        doc["body"] = json!([before, split, each, read]);
        assert_eq!(open(&doc).is_some(), kind == "stop", "after {kind}");
        // Only Continue can reach the read on the following round.
        doc["body"] = json!([before, split, each]);
        doc["body"][2]["body"] = json!([read, revoke, jump, restore]);
        assert_eq!(
            open(&doc).is_some(),
            kind != "continue",
            "next round after {kind}"
        );
    }
}

#[test]
fn mixed_call_text_follows_ids_and_counts_each_step_once() {
    let mut doc = good();
    doc["variables"]
        .as_array_mut()
        .unwrap()
        .push(var("team", "Text", "input"));
    let mixed = json!({"kind":"text_parts","parts":[
        {"kind":"text","id":"team"},{"kind":"literal","value":"{team}\n"},
        {"kind":"text","id":"team"}
    ]});
    doc["body"][0]["inputs"]["tidy-in"] = mixed.clone();
    let mut draft = open(&doc).unwrap();
    assert_eq!(saved(&draft), doc);
    assert_eq!(
        draft.editor().document().input_used_by(&id("team")),
        Some(vec![&id("call")])
    );
    draft
        .dispatch(Command::RenameVariable {
            workflow: id("flow"),
            revision: 1,
            variable: id("team"),
            name: "Renamed".into(),
        })
        .unwrap();
    let mut inner = draft.open_subflow(&id("tidy")).unwrap();
    inner
        .dispatch(Command::RenameVariable {
            workflow: id("tidy"),
            revision: inner.editor().document().revision(),
            variable: id("tidy-in"),
            name: "New port".into(),
        })
        .unwrap();
    set(&mut draft, vec![inner.as_subflow()]).unwrap();
    let saved_doc = saved(&draft);
    assert_eq!(saved_doc["body"][0]["inputs"]["tidy-in"], mixed);
    assert_eq!(saved(&open(&saved_doc).unwrap()), saved_doc);

    // No resolution by display name, forward read or lookup in the callee.
    for source in ["Renamed", "name", "tidy-in"] {
        let mut bad = saved_doc.clone();
        bad["body"][0]["inputs"]["tidy-in"]["parts"][2]["id"] = json!(source);
        assert!(open(&bad).is_none(), "{source}");
    }
    for kind in ["integer", "row_count", "secret", "session"] {
        doc["body"][0]["inputs"]["tidy-in"]["parts"][0]["kind"] = json!(kind);
        assert!(open(&doc).is_none(), "{kind}");
    }
}

#[test]
fn copied_call_rebinds_only_its_loop_item_in_every_position() {
    let split = json!({"id":"split","kind":"action","action":"text.split","version":1,
        "inputs":{"text":text("a,b"),"delimiter":text(",")},"outputs":{"parts":"parts"}});
    let mixed = json!({"kind":"text_parts","parts":[
        {"kind":"text","id":"item"},{"kind":"text","id":"team"},
        {"kind":"literal","value":"{item}"},{"kind":"text","id":"item"}
    ]});
    let inside = call("call", "tidy", json!({"tidy-in":mixed}), json!({}));
    let each = json!({"id":"each","kind":"for_each","items":"parts","item":"item","body":[inside]});
    let doc = flow(
        json!([tidy()]),
        json!([
            var("parts", "List", "local"),
            var("item", "Text", "local"),
            var("team", "Text", "input")
        ]),
        json!([split, each]),
    );
    let mut draft = open(&doc).unwrap();
    draft
        .dispatch(Command::DuplicateForEach {
            slot: after(&draft, Some("each")),
            node_id: id("each"),
            nodes: vec![(id("each"), id("again")), (id("call"), id("second"))],
            items: vec![(
                id("item"),
                Variable {
                    id: id("copy"),
                    name: "Copy".into(),
                    ty: Scalar::Text,
                    scope: Scope::Local,
                },
            )],
        })
        .unwrap();
    let copy = saved(&draft);
    let mut expected = mixed;
    for index in [0, 3] {
        expected["parts"][index]["id"] = json!("copy");
    }
    assert_eq!(copy["body"][2]["body"][0]["inputs"]["tidy-in"], expected);
    assert_eq!(saved(&open(&copy).unwrap()), copy);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), content(&open(&doc).unwrap()));
}

#[test]
fn parts_need_a_text_port_and_a_bounded_typed_reference() {
    use lensweft_editor::{Action, Bindings, MessagePart, MAX_MESSAGE_PARTS};
    let mut doc = good();
    doc["variables"]
        .as_array_mut()
        .unwrap()
        .push(var("team", "Text", "input"));
    doc["subflows"][0]["variables"]
        .as_array_mut()
        .unwrap()
        .push(var("number", "Integer", "input"));
    let mut draft = open(&doc).unwrap();
    let set_call = |port: &str, parts| Command::SetCall {
        workflow: id("flow"),
        revision: 1,
        node_id: id("call"),
        inputs: [(id(port), Input::TextParts(parts))].into(),
        outputs: [(id("tidy-out"), id("name"))].into(),
    };
    let team = MessagePart::Text(id("team"));
    for bad in [
        set_call("number", vec![team.clone()]),
        set_call("tidy-in", vec![MessagePart::Literal("only".into())]),
        set_call("tidy-in", vec![team.clone(); MAX_MESSAGE_PARTS + 1]),
        set_call(
            "tidy-in",
            vec![team.clone(), MessagePart::Literal("a".repeat(8193))],
        ),
        set_call("tidy-in", vec![MessagePart::Boolean(id("team"))]),
        set_call("tidy-in", vec![MessagePart::Text(id("name"))]),
    ] {
        assert!(draft.dispatch(bad).is_err());
        assert_eq!(saved(&draft), doc);
    }
    let parts = vec![MessagePart::Literal("{}".into()), team];
    let bindings = Bindings {
        inputs: [("text".into(), Input::TextParts(parts.clone()))].into(),
        outputs: [("text".into(), id("name"))].into(),
    };
    assert_eq!(
        Action::catalog("text.trim", 1, bindings),
        Err(EditError::InvalidBinding)
    );
    draft.dispatch(set_call("tidy-in", parts)).unwrap();
    assert_eq!(
        saved(&draft)["body"][0]["inputs"]["tidy-in"]["kind"],
        "text_parts"
    );
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(content(&draft), content(&open(&doc).unwrap()));
}

#[test]
fn pending_sibling_call_keeps_the_declaration_it_mapped() {
    use lensweft_editor::MessagePart;
    for input in [
        Some(Input::TextParts(vec![
            MessagePart::Text(id("s")),
            MessagePart::Literal("/".into()),
            MessagePart::Text(id("s")),
        ])),
        Some(Input::Variable(id("s"))),
        None, // Map only the output.
    ] {
        check_pending_sibling(input);
    }
}

fn check_pending_sibling(input: Option<Input>) {
    let sibling = json!({"id":"caller","name":"Caller","layout":{"positions":{}},
        "variables":[var("s","Text","input"),var("dest","Text","local")],"body":[]});
    let mut parent = open(&flow(json!([tidy(), sibling]), json!([]), json!([]))).unwrap();
    let mut target = parent.open_subflow(&id("tidy")).unwrap();
    let declare = |draft: &WorkflowDraft, name: &str| {
        let workflow = id("tidy");
        let revision = draft.editor().document().revision();
        let variable = Variable {
            id: id("x"),
            name: name.into(),
            ty: Scalar::Text,
            scope: if input.is_some() {
                Scope::Input
            } else {
                Scope::Output
            },
        };
        if input.is_some() {
            Command::DeclareWorkflowInput {
                workflow,
                revision,
                variable,
            }
        } else {
            Command::DeclareWorkflowOutput {
                workflow,
                revision,
                variable,
            }
        }
    };
    target.dispatch(declare(&target, "Original")).unwrap();
    let empty = parent.open_subflow(&id("caller")).unwrap().as_subflow();
    set(&mut parent, vec![target.as_subflow(), empty.clone()]).unwrap();
    let calling = |parent: &WorkflowDraft| {
        let mut caller = parent.open_subflow(&id("caller")).unwrap();
        caller
            .dispatch(Command::InsertCall {
                slot: after(&caller, None),
                node_id: id("inner"),
                subflow: id("tidy"),
                inputs: input
                    .clone()
                    .map(|value| (id("x"), value))
                    .into_iter()
                    .collect(),
                outputs: input
                    .is_none()
                    .then(|| (id("x"), id("dest")))
                    .into_iter()
                    .collect(),
            })
            .unwrap();
        caller.as_subflow()
    };
    let pending = calling(&parent);
    target.dispatch(Command::Undo).unwrap();
    target.dispatch(declare(&target, "Replacement")).unwrap();
    let command = Command::SetSubflows {
        workflow: id("flow"),
        revision: parent.editor().document().revision(),
        subflows: vec![target.as_subflow(), pending],
    };
    let bytes = parent.to_bytes().unwrap();
    let history = parent.editor().history_state();
    let preview = parent.would_take(command.clone());
    assert_eq!(parent.dispatch(command), Err(EditError::InvalidId));
    assert!(preview.is_err());
    assert_eq!(parent.to_bytes().unwrap(), bytes);
    assert_eq!(parent.editor().history_state(), history);

    // An unused port can change. A newly opened caller sees that declaration.
    set(&mut parent, vec![target.as_subflow(), empty]).unwrap();
    let fresh = calling(&parent);
    set(&mut parent, vec![target.as_subflow(), fresh]).unwrap();
    let applied = content(&parent);
    parent.dispatch(Command::Undo).unwrap();
    parent.dispatch(Command::Undo).unwrap();
    parent.redo().unwrap();
    parent.redo().unwrap();
    assert_eq!(content(&parent), applied);
    let mut reopened = open(&saved(&parent)).unwrap();
    let all = reopened.editor().document().subflows().to_vec();
    set(&mut reopened, all).unwrap();
    assert_eq!(content(&reopened), applied);
}

fn extraction(draft: &WorkflowDraft, steps: &[&str]) -> lensweft_editor::SubflowSelection {
    let document = draft.editor().document();
    lensweft_editor::SubflowSelection {
        workflow: document.id().clone(),
        revision: document.revision(),
        owner: None,
        scope: Vec::new(),
        steps: steps.iter().map(|step| id(step)).collect(),
        name: "Extracted".into(),
        subflow: id("extracted"),
        call: id("replacement"),
    }
}

#[test]
fn extraction_is_by_identity_and_moves_step_metadata() {
    let mut document = good();
    document["variables"][0]["name"] = json!("Same name");
    document["variables"][1]["name"] = json!("Same name");
    document["variables"][1]["scope"] = json!("output");
    document["body"][1]["label"] = json!("Named");
    document["layout"] = json!({
        "positions":{"after":{"x":10,"y":20}},
        "horizontal_positions":{"after":{"x":20,"y":10}},
        "groups":[{"id":"group","name":"Group","members":["call","after"]}]
    });
    let mut draft = open(&document).unwrap();
    let selection = extraction(&draft, &["after"]);
    let preview = draft.preview_subflow(&selection).unwrap();
    assert_eq!(preview.inputs.len(), 1);
    assert_eq!(preview.inputs[0].caller, id("name"));
    assert_eq!(preview.inputs[0].port.scope, Scope::Input);
    assert_eq!(preview.inputs[0].port.name, "Same name");
    assert_eq!(preview.outputs.len(), 1);
    assert_eq!(preview.outputs[0].caller, id("again"));
    assert_eq!(preview.outputs[0].port.scope, Scope::Output);
    assert_ne!(preview.inputs[0].port.id, preview.outputs[0].port.id);
    assert_eq!(draft.editor().undo_depth(), 0);

    draft.dispatch(Command::ExtractSubflow(selection)).unwrap();
    let wire = saved(&draft);
    assert_eq!(wire["subflows"][1]["body"][0]["id"], "after");
    assert_eq!(wire["subflows"][1]["body"][0]["label"], "Named");
    assert_eq!(wire["subflows"][1]["layout"]["positions"]["after"]["x"], 10);
    assert_eq!(
        wire["subflows"][1]["layout"]["horizontal_positions"]["after"]["x"],
        20
    );
    assert_eq!(wire["layout"]["groups"][0]["members"], json!(["call"]));
    assert_eq!(
        wire["subflows"][1]["layout"]["groups"][0]["members"],
        json!(["after"])
    );
    assert!(open(&wire).is_some());
    draft.dispatch(Command::Undo).unwrap();
    let mut undone = saved(&draft);
    undone["revision"] = document["revision"].clone();
    assert_eq!(undone, document);
}

fn check_extraction_refused(
    draft: &mut WorkflowDraft,
    selection: lensweft_editor::SubflowSelection,
    reason: lensweft_editor::SubflowRefusal,
) {
    let bytes = draft.to_bytes().unwrap();
    let state = draft.editor().history_state();
    let expected = EditError::ExtractSubflow(reason);
    assert_eq!(draft.preview_subflow(&selection), Err(expected.clone()));
    assert_eq!(
        draft.dispatch(Command::ExtractSubflow(selection)),
        Err(expected)
    );
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().history_state(), state);
}

#[test]
fn extraction_refuses_partial_outputs_and_non_siblings() {
    use lensweft_editor::SubflowRefusal;

    let choose = json!({
        "id":"choose","kind":"if","condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
        "then":[trim("make",text("x"),"result")],"else":[]
    });
    let document = flow(
        json!([]),
        json!([var("result", "Text", "output")]),
        json!([choose, {"id":"log","kind":"action","action":"system.log","version":1,"inputs":{"message":text("done")},"outputs":{}}]),
    );
    let mut draft = open(&document).unwrap();
    let selection = extraction(&draft, &["choose"]);
    check_extraction_refused(
        &mut draft,
        selection,
        SubflowRefusal::ConditionalOutput(id("result")),
    );
    let selection = extraction(&draft, &["choose", "make"]);
    check_extraction_refused(&mut draft, selection, SubflowRefusal::Selection);
    let mut selection = extraction(&draft, &["log"]);
    selection.call = id("make");
    check_extraction_refused(&mut draft, selection, SubflowRefusal::Identity(id("make")));
}

#[test]
fn extraction_refuses_a_loop_jump_and_a_list_input() {
    use lensweft_editor::SubflowRefusal;
    let split = json!({"id":"split","kind":"action","action":"text.split","version":1,
        "inputs":{"text":text("one,two"),"delimiter":text(",")},
        "outputs":{"parts":"items"}});
    let each = json!({"id":"each","kind":"for_each","items":"items","item":"item",
        "body":[{"id":"leave","kind":"break","version":1}]});
    let document = flow(
        json!([]),
        json!([var("items", "List", "local"), var("item", "Text", "local")]),
        json!([split, each]),
    );
    let mut draft = open(&document).unwrap();
    let selection = extraction(&draft, &["each"]);
    check_extraction_refused(
        &mut draft,
        selection,
        SubflowRefusal::CannotPass(id("items")),
    );
    let mut selection = extraction(&draft, &["leave"]);
    selection.scope.push(BranchStep {
        parent: id("each"),
        branch: Branch::Body,
    });
    check_extraction_refused(&mut draft, selection, SubflowRefusal::OuterJump);
}

#[test]
fn extraction_refuses_when_the_subflow_or_expanded_plan_is_full() {
    use lensweft_editor::SubflowRefusal;
    let log = |node: &str| {
        json!({"id":node,"kind":"action","action":"system.log","version":1,
        "inputs":{"message":text("ok")},"outputs":{}})
    };
    let subflows: Value = (0..64)
        .map(|n| {
            json!({"id":format!("flow-{n}"),"name":"Empty",
        "body":[],"variables":[],"layout":{"positions":{}}})
        })
        .collect();
    let mut full = open(&flow(subflows, json!([]), json!([log("log")]))).unwrap();
    let selection = extraction(&full, &["log"]);
    check_extraction_refused(&mut full, selection, SubflowRefusal::SubflowLimit);
    let logs = (0..256).map(|n| log(&format!("log-{n}"))).collect();
    let mut full = open(&flow(json!([]), json!([]), Value::Array(logs))).unwrap();
    let selection = extraction(&full, &["log-0"]);
    check_extraction_refused(&mut full, selection, SubflowRefusal::PlanLimit);
}

#[test]
fn extraction_refuses_a_file_over_the_wire_limit() {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, SubflowRefusal};

    let mut draft = open(&good()).unwrap();
    let mut selection = extraction(&draft, &["after"]);
    selection.name = "x".repeat(MAX_WORKFLOW_BYTES);
    check_extraction_refused(&mut draft, selection, SubflowRefusal::WireLimit);
}

#[test]
fn extraction_accepts_a_read_with_two_possible_value_origins() {
    let document = flow(
        json!([]),
        json!([
            var("flag", "Boolean", "input"),
            var("value", "Text", "local")
        ]),
        json!([
            {"id":"initial","kind":"action","action":"var.set","version":2,
                "inputs":{"value":text("one")},"outputs":{"value":"value"}},
            {"id":"choose","kind":"if","version":2,"condition":from("flag"),
                "then":[trim("replace",text("two"),"value")],"else":[]},
            {"id":"say","kind":"action","action":"system.log","version":1,
                "inputs":{"message":from("value")},"outputs":{}}
        ]),
    );
    let mut draft = open(&document).unwrap();
    let selection = extraction(&draft, &["choose", "say"]);
    draft.preview_subflow(&selection).unwrap();
    draft.dispatch(Command::ExtractSubflow(selection)).unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
}

fn scope_fixture() -> WorkflowDraft {
    let subflow = json!({
        "id": "child", "name": "Child", "layout": {"positions": {}},
        "variables": [var("given", "DataTable", "input")],
        "body": [
            {"id":"log", "kind":"action", "action":"system.log", "version":1,
                "inputs":{"message":text("Hello")}, "outputs":{}},
            {"id":"count", "kind":"action", "action":"system.log", "version":1,
                "inputs":{"message":{"kind":"text_parts","parts":[{"kind":"row_count","id":"given"}]}},
                "outputs":{}}
        ]
    });
    open(&flow(json!([subflow]), json!([]), json!([]))).unwrap()
}

fn portless_call_fixture(parent: &str, message: &str) -> WorkflowDraft {
    let helper = json!({
        "id": "helper", "name": "Helper", "layout": {"positions": {}}, "variables": [],
        "body": [{"id":"helper-log","kind":"action","action":"system.log","version":1,
            "inputs":{"message":text(message)},"outputs":{}}]
    });
    let child = json!({
        "id": "child", "name": "Child", "layout": {"positions": {}}, "variables": [],
        "body": [call("call", "helper", json!({}), json!({}))]
    });
    let mut document = flow(json!([helper, child]), json!([]), json!([]));
    document["workflow_id"] = json!(parent);
    open(&document).unwrap()
}

fn paste_portless_call(
    draft: &mut WorkflowDraft,
    steps: lensweft_editor::CopiedSteps,
    new_id: &str,
) -> Result<(), EditError> {
    draft.dispatch(Command::InsertSteps {
        slot: after(draft, Some("call")),
        steps: Box::new(steps),
        nodes: vec![(id("call"), id(new_id))],
        locals: vec![],
    })
}

#[test]
fn portless_call_copy_cannot_change_its_callee() {
    let a = portless_call_fixture("parent-a", "First");
    let b = portless_call_fixture("parent-b", "Second");
    let source = a.open_subflow(&id("child")).unwrap();
    let copied = source.copy_steps(&[], &[id("call")]).unwrap();
    let mut target = b.open_subflow(&id("child")).unwrap();
    let before = target.to_bytes().unwrap();
    assert_eq!(
        paste_portless_call(&mut target, copied, "copy"),
        Err(EditError::WrongWorkflow)
    );
    assert_eq!(target.to_bytes().unwrap(), before);
    assert_eq!(target.editor().undo_depth(), 0);
}

#[test]
fn paste_refuses_step_ids_owned_by_the_parent_or_a_sibling() {
    let parent = portless_call_fixture("parent", "Hello");
    let mut child = parent.open_subflow(&id("child")).unwrap();
    let copied = child.copy_steps(&[], &[id("call")]).unwrap();
    let before = child.to_bytes().unwrap();
    for taken in ["helper-log", "helper", "parent"] {
        assert_eq!(
            paste_portless_call(&mut child, copied.clone(), taken),
            Err(EditError::DuplicateNode(id(taken)))
        );
    }
    assert_eq!(child.to_bytes().unwrap(), before);
    assert_eq!(child.editor().undo_depth(), 0);
}

#[test]
fn portless_call_copy_survives_edits_and_can_be_copied_after_reopening() {
    let mut parent = portless_call_fixture("parent", "Hello");
    let source = parent.open_subflow(&id("child")).unwrap();
    let copied = source.copy_steps(&[], &[id("call")]).unwrap();
    let mut child = parent.open_subflow(&id("child")).unwrap();
    paste_portless_call(&mut child, copied.clone(), "copy").unwrap();
    let helper = parent
        .editor()
        .document()
        .subflow(&id("helper"))
        .unwrap()
        .clone();
    set(&mut parent, vec![helper, child.as_subflow()]).unwrap();
    parent.dispatch(Command::Undo).unwrap();
    parent.redo().unwrap();
    let mut child = parent.open_subflow(&id("child")).unwrap();
    paste_portless_call(&mut child, copied, "second-copy").unwrap();

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("workflow.json");
    parent.save_as(&file).unwrap();
    let OpenedWorkflow::Editable(parent) = lensweft_editor::workflow::open(&file).unwrap() else {
        panic!("saved parent is editable");
    };
    let mut child = parent.open_subflow(&id("child")).unwrap();
    let copied = child.copy_steps(&[], &[id("call")]).unwrap();
    paste_portless_call(&mut child, copied, "fresh-copy").unwrap();
}

#[test]
fn paste_is_checked_in_the_subflow_scope() {
    let mut draft = scope_fixture().open_subflow(&id("child")).unwrap();
    let steps = draft.copy_steps(&[], &[id("log")]).unwrap();
    let document = draft.editor().document();
    draft
        .dispatch(Command::InsertSteps {
            slot: InsertionSlot {
                workflow: document.id().clone(),
                revision: document.revision(),
                scope: vec![],
                left: Some(id("count")),
                right: None,
            },
            steps: Box::new(steps),
            nodes: vec![(id("log"), id("pasted"))],
            locals: vec![],
        })
        .unwrap();
    let document = draft.editor().document();
    assert!(document.is_subflow());
    assert_eq!(document.body().last().unwrap().id(), &id("pasted"));
}

#[test]
fn setting_no_subflows_in_a_subflow_draft_changes_nothing() {
    let mut draft = scope_fixture().open_subflow(&id("child")).unwrap();
    let original = draft.editor().document().clone();
    let history = draft.editor().history_state();
    draft
        .dispatch(Command::SetSubflows {
            workflow: original.id().clone(),
            revision: original.revision(),
            subflows: vec![],
        })
        .unwrap();
    assert!(draft.editor().document().is_subflow());
    assert_eq!(draft.editor().document(), &original);
    assert_eq!(draft.editor().history_state(), history);

    assert_eq!(
        draft.dispatch(Command::SetSubflows {
            workflow: original.id().clone(),
            revision: original.revision(),
            subflows: vec![Subflow::new(id("nested"), "Nested".into()).unwrap()],
        }),
        Err(EditError::InvalidScope)
    );
    assert_eq!(draft.editor().document(), &original);
    assert_eq!(draft.editor().history_state(), history);
}

#[test]
fn editing_commands_keep_the_subflow_scope_and_its_sibling_signatures() {
    use lensweft_editor::{
        formula::{Formula, Part, FORMULA_STEP},
        Action, Binding, Bindings, Change, Control, DirectedFieldRole, FieldEdit, IfV2Condition,
        Orientation, Retry, SavedValue,
    };

    let mut wire: Value = serde_json::from_slice(&scope_fixture().to_bytes().unwrap()).unwrap();
    let children = wire["subflows"].as_array_mut().unwrap();
    let child = &mut children[0];
    child["variables"].as_array_mut().unwrap().extend([
        var("arg", "Text", "input"),
        var("structured", "JSON", "input"),
        var("unused", "Text", "output"),
        var("clean", "Text", "local"),
        var("clean-other", "Text", "local"),
        var("parts", "List", "local"),
        var("other-parts", "List", "local"),
        var("item", "Text", "local"),
    ]);
    let split = |step, output| {
        json!({"id":step,"kind":"action","action":"text.split","version":1,
            "inputs":{"text":text("a,b"),"delimiter":text(",")},"outputs":{"parts":output}})
    };
    child["body"].as_array_mut().unwrap().extend([
        trim("trim", text(" clean "), "clean"),
        trim("trim-other", text(" clean "), "clean-other"),
        split("split", "parts"),
        split("other-split", "other-parts"),
        json!({"id":"each","kind":"for_each","items":"parts","item":"item","body":[]}),
        json!({"id":"gate","kind":"if","version":2,"condition":{"kind":"literal",
            "value":{"type":"Boolean","value":true}},"then":[],"else":[]}),
        json!({"id":"try","kind":"try","version":1,"attempts":1,"wait_seconds":0,"body":[],"catch":[]}),
        call("call", "tidy", json!({"tidy-in":text(" one ")}), json!({})),
    ]);
    children.insert(0, tidy());
    let parent = open(&wire).unwrap();
    let draft = parent.open_subflow(&id("child")).unwrap();
    let document = draft.editor().document();
    let slot = |left: Option<&str>, right: Option<&str>| InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    };
    let end = || slot(Some("call"), None);
    let variable = |key: &str, ty, scope| Variable {
        id: id(key),
        name: key.to_owned(),
        ty,
        scope,
    };
    let local = |key| variable(key, Scalar::Text, Scope::Local);
    let input = || variable("fresh", Scalar::Text, Scope::Input);
    let trim = || {
        Action::catalog(
            "text.trim",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text(" other ".into()))].into(),
                outputs: [("text".into(), id("fresh"))].into(),
            },
        )
        .unwrap()
    };
    let change = || Change::Input {
        key: "text".into(),
        value: Some(Input::Text("new".into())),
    };
    let copied = draft.copy_steps(&[], &[id("call")]).unwrap();

    macro_rules! command {
        ($kind:ident { $($fields:tt)* }) => {
            Command::$kind { workflow: document.id().clone(), revision: document.revision(), $($fields)* }
        };
    }
    // Exercise every draft command, including copy/duplicate paths that
    // run the encoder and SetSubflows, which must keep the borrowed signatures.
    let commands = [
        Command::InsertControl {
            slot: end(),
            node_id: id("new"),
            kind: Control::Stop,
        },
        command!(AddVariable {
            variable: local("fresh")
        }),
        command!(DeclareWorkflowInput { variable: input() }),
        command!(DeclareWorkflowInputWithDefault {
            variable: input(),
            value: Some(SavedValue::Text("value".into()))
        }),
        command!(RemoveWorkflowInput {
            variable: id("arg")
        }),
        command!(DeclareWorkflowOutput {
            variable: variable("fresh", Scalar::Text, Scope::Output)
        }),
        command!(RemoveWorkflowOutput {
            variable: id("unused")
        }),
        command!(SetBinding {
            node_id: id("log"),
            binding: Binding::LogMessage("new log".into())
        }),
        command!(EditFields {
            edits: ["trim", "trim-other"]
                .into_iter()
                .map(|node| FieldEdit {
                    node_id: id(node),
                    action: "text.trim".into(),
                    version: 1,
                    role: DirectedFieldRole::Input,
                    change: change(),
                })
                .collect()
        }),
        command!(SetBindingWithLocal {
            node_id: id("trim"),
            action: "text.trim".into(),
            version: 1,
            output: "text".into(),
            variable: local("fresh")
        }),
        Command::InsertAction {
            slot: end(),
            node_id: id("new"),
            action: Action::Log {
                message: "new log".into(),
            },
        },
        Command::InsertIf {
            slot: end(),
            node_id: id("new"),
            condition: true,
        },
        Command::InsertForEach {
            slot: end(),
            node_id: id("new"),
            items: id("parts"),
            item: local("fresh"),
        },
        Command::InsertTry {
            slot: end(),
            node_id: id("new"),
            retry: Retry::ONCE,
        },
        Command::InsertCall {
            slot: end(),
            node_id: id("new"),
            subflow: id("tidy"),
            inputs: [(id("tidy-in"), Input::Text("a".into()))].into(),
            outputs: BTreeMap::new(),
        },
        command!(SetCall {
            node_id: id("call"),
            inputs: [(id("tidy-in"), Input::Text("other".into()))].into(),
            outputs: BTreeMap::new()
        }),
        command!(SetSubflows { subflows: vec![] }),
        Command::InsertIfV2 {
            slot: end(),
            node_id: id("new"),
            condition: IfV2Condition::Literal(true),
        },
        Command::InsertActionWithLocals {
            slot: end(),
            node_id: id("new"),
            action: trim(),
            variables: vec![local("fresh")],
        },
        command!(ChangeAction {
            node_id: id("trim"),
            action: trim(),
            variables: vec![local("fresh")]
        }),
        command!(WriteStep {
            step: FORMULA_STEP,
            slot: Some(end()),
            node_id: id("new"),
            bindings: Bindings {
                inputs: [(
                    "formula".into(),
                    Input::Json(
                        Formula::new(Part::Text("word".into()))
                            .unwrap()
                            .setting()
                            .unwrap()
                    )
                )]
                .into(),
                outputs: [("value".into(), id("fresh"))].into(),
            },
            variables: vec![local("fresh")]
        }),
        command!(DeleteAction {
            scope: vec![],
            node_id: id("log")
        }),
        command!(DeleteIfV2 {
            scope: vec![],
            node_id: id("gate")
        }),
        command!(DeleteForEach {
            scope: vec![],
            node_id: id("each")
        }),
        Command::MoveForEach {
            slot: end(),
            node_id: id("each"),
        },
        Command::DuplicateForEach {
            slot: slot(Some("each"), Some("gate")),
            node_id: id("each"),
            nodes: vec![(id("each"), id("new"))],
            items: vec![(id("item"), local("fresh"))],
        },
        Command::DuplicateIfV2 {
            slot: slot(Some("gate"), Some("try")),
            node_id: id("gate"),
            nodes: vec![(id("gate"), id("new"))],
            locals: vec![],
        },
        command!(SetForEachItems {
            node_id: id("each"),
            items: id("other-parts")
        }),
        command!(RenameForEachItem {
            node_id: id("each"),
            name: "Renamed".into()
        }),
        command!(ChangeForEach {
            node_id: id("each"),
            items: id("other-parts"),
            name: "Renamed".into()
        }),
        command!(RenameVariable {
            variable: id("given"),
            name: "Renamed".into()
        }),
        command!(SetSavedValue {
            variable: id("arg"),
            value: Some(SavedValue::Text("value".into()))
        }),
        Command::MoveAction {
            slot: end(),
            node_id: id("log"),
        },
        Command::MoveIfV2 {
            slot: end(),
            node_id: id("gate"),
        },
        command!(DeleteTry {
            scope: vec![],
            node_id: id("try")
        }),
        Command::MoveTry {
            slot: end(),
            node_id: id("try"),
        },
        Command::DuplicateTry {
            slot: slot(Some("try"), Some("call")),
            node_id: id("try"),
            nodes: vec![(id("try"), id("new"))],
            items: vec![],
        },
        command!(SetTryRetry {
            node_id: id("try"),
            retry: Retry::new(2, 1).unwrap()
        }),
        command!(DeleteSteps {
            scope: vec![],
            nodes: vec![id("log"), id("count")]
        }),
        Command::MoveSteps {
            slot: end(),
            nodes: vec![id("log"), id("count")],
        },
        Command::InsertSteps {
            slot: end(),
            steps: Box::new(copied),
            nodes: vec![(id("call"), id("new"))],
            locals: vec![],
        },
        command!(RenameStep {
            node_id: id("log"),
            label: Some("Named".into())
        }),
        command!(SetBlock {
            block: None,
            name: "Logs".into(),
            steps: vec![id("log"), id("count")]
        }),
        Command::SetOrientation(Orientation::Horizontal),
    ];
    let assert_scope = |child: &WorkflowDraft| {
        let document = child.editor().document();
        assert!(document.is_subflow());
        assert_eq!(
            document
                .callable()
                .iter()
                .map(|one| one.id())
                .collect::<Vec<_>>(),
            [&id("tidy")]
        );
    };
    for command in commands {
        let mut child = parent.open_subflow(&id("child")).unwrap();
        child
            .dispatch(command.clone())
            .unwrap_or_else(|error| panic!("{command:?}: {error:?}"));
        assert_scope(&child);
        if child.editor().undo_depth() > 0 {
            child
                .dispatch(Command::Undo)
                .unwrap_or_else(|error| panic!("undo {command:?}: {error:?}"));
            assert_scope(&child);
            child
                .redo()
                .unwrap_or_else(|error| panic!("redo {command:?}: {error:?}"));
            assert_scope(&child);
        }
    }

    // Extract is applied to the parent, including when the source is a child.
    // A child on its own cannot acquire a nested subflow.
    let mut child = parent.open_subflow(&id("child")).unwrap();
    let extract = Command::ExtractSubflow(lensweft_editor::SubflowSelection {
        workflow: document.id().clone(),
        revision: document.revision(),
        owner: None,
        scope: vec![],
        steps: vec![id("log")],
        name: "Nested".into(),
        subflow: id("nested"),
        call: id("nested-call"),
    });
    assert!(child.dispatch(extract).is_err());
    assert_scope(&child);
    assert_eq!(child.editor().undo_depth(), 0);

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("workflow.json");
    let mut parent = parent;
    parent.save_as(&file).unwrap();
    let OpenedWorkflow::Editable(reopened) = lensweft_editor::workflow::open(&file).unwrap() else {
        panic!("saved parent is editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), parent.to_bytes().unwrap());
    assert_scope(&reopened.open_subflow(&id("child")).unwrap());
}

#[test]
fn run_projections_keep_the_original_document_scope() {
    let parent = scope_fixture();
    let child = parent.open_subflow(&id("child")).unwrap();
    let document = child.editor().document();
    for projected in [
        document.up_to(&id("count")).unwrap(),
        document.action_only(&id("count")).unwrap(),
    ] {
        assert!(projected.is_subflow());
        assert_eq!(projected.variables(), document.variables());
        assert_eq!(projected.body().last().unwrap().id(), &id("count"));
    }
    assert!(!parent.editor().document().is_subflow());
}

#[test]
fn an_opened_file_adopts_subflow_scope_when_installed_in_a_parent() {
    let standalone = json!({
        "schema_version": 1, "workflow_id": "imported", "name": "Imported", "revision": 1,
        "resources": [], "layout": {"positions": {}}, "subflows": [], "variables": [],
        "body": [{"id":"imported-log","kind":"action","action":"system.log","version":1,
            "inputs":{"message":text("Imported")}, "outputs":{}}]
    });
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("imported.json");
    std::fs::write(&file, serde_json::to_vec(&standalone).unwrap()).unwrap();
    let OpenedWorkflow::Editable(imported) = lensweft_editor::workflow::open(&file).unwrap() else {
        panic!("standalone file is editable");
    };
    assert!(!imported.editor().document().is_subflow());

    let mut parent = scope_fixture();
    set(&mut parent, vec![imported.as_subflow()]).unwrap();
    assert!(!parent.editor().document().is_subflow());
    let child = parent.open_subflow(&id("imported")).unwrap();
    assert!(child.editor().document().is_subflow());
    assert_eq!(
        child.editor().document().body(),
        imported.editor().document().body()
    );
}
