//! Copies of saved table steps inside a container, and Redo across edit kinds.
use lensweft_editor::{
    workflow::{column_identity::saved::decode_for_run, OpenedWorkflow, WorkflowDraft},
    Branch, BranchStep, Command, Id, InsertionSlot, Variable,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn literal(ty: &str, value: Value) -> Value {
    json!({"kind": "literal", "value": {"type": ty, "value": value}})
}

fn table(id: &str) -> Value {
    json!({"kind": "variable", "id": id})
}

fn filter(node: &str, source: &str, destination: &str) -> Value {
    json!({
        "kind": "action", "id": node, "action": "data.filter", "version": 1,
        "inputs": {"table": table(source), "condition": literal("JSON", json!({"all": [{
            "column": {"table_id": source, "provider_id": "p", "schema_id": "s",
                       "schema_revision": "r", "column_id": "c"},
            // The same text as a table ID is still only text.
            "op": "eq", "text": "temp"
        }]}))},
        "outputs": {"table": destination}
    })
}

fn join(node: &str, left: &str, right: &str) -> Value {
    let text = |value: &str| json!({"type": "Text", "value": value});
    let column = |table: &str| {
        json!({"type": "Record", "value": {
            "table_id": text(table), "provider_id": text("p"), "schema_id": text(table),
            "schema_revision": text("r"), "column_id": text("c")}})
    };
    let pair = json!({"type": "Record", "value": {"left": column(left), "right": column(right)}});
    json!({
        "kind": "action", "id": node, "action": "data.join", "version": 1,
        "inputs": {"left": table(left), "right": table(right),
                   "keys": literal("List", json!([pair])),
                   "mode": literal("Text", json!("inner")),
                   "cardinality": literal("Text", json!("one_to_one"))},
        "outputs": {"table": "joined", "unmatched": "unmatched"}
    })
}

fn split() -> Value {
    json!({"kind": "action", "id": "split", "action": "text.split", "version": 1,
           "inputs": {"text": literal("Text", json!("a,b")), "delimiter": literal("Text", json!(","))},
           "outputs": {"parts": "parts"}})
}

fn trim(node: &str) -> Value {
    json!({"kind": "action", "id": node, "action": "text.trim", "version": 1,
           "inputs": {"text": literal("Text", json!(" a "))}, "outputs": {"text": "clean"}})
}

fn open(body: Value, with_item: bool) -> WorkflowDraft {
    let mut variables: Vec<_> = [
        ("rows", "DataTable", "input"),
        ("other", "DataTable", "input"),
        ("temp", "DataTable", "local"),
        ("joined", "DataTable", "local"),
        ("unmatched", "DataTable", "local"),
        ("clean", "Text", "local"),
        ("parts", "List", "local"),
    ]
    .into_iter()
    .map(|(name, ty, scope)| json!({"id": name, "name": name, "type": ty, "scope": scope}))
    .collect();
    if with_item {
        variables.push(json!({"id": "word", "name": "word", "type": "Text", "scope": "local"}));
    }
    let bytes = serde_json::to_vec(&json!({
        "schema_version": 1, "workflow_id": "flow", "name": "Copies", "revision": 3,
        "variables": variables, "resources": [], "subflows": [], "body": body, "layout": {"positions": {}}
    }))
    .unwrap();
    let OpenedWorkflow::Editable(draft) = decode_for_run(&bytes).unwrap() else {
        panic!("the synthetic file must open for editing")
    };
    draft
}

fn wire(d: &WorkflowDraft) -> Value {
    let mut wire: Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
    wire["revision"] = json!(0);
    wire
}

fn slot(d: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}

fn gate(then: Value) -> Value {
    json!({"kind": "if", "id": "gate", "version": 2,
           "condition": literal("Boolean", json!(true)), "then": then, "else": []})
}

#[test]
fn copied_if_rebinds_bare_and_paired_column_references_to_its_own_tables() {
    let mut d = open(
        json!([gate(json!([
            filter("keep", "rows", "temp"),
            join("match", "temp", "other")
        ]))]),
        false,
    );
    let before = wire(&d);
    let declared: Vec<Variable> = d
        .editor()
        .container_copy_declarations(&id("gate"))
        .unwrap()
        .into_iter()
        .cloned()
        .collect();
    let locals = declared
        .into_iter()
        .map(|old| {
            let name = format!("{}_2", old.id.as_str());
            let fresh = Variable {
                id: id(&name),
                name,
                ..old.clone()
            };
            (old.id, fresh)
        })
        .collect();
    d.dispatch(Command::DuplicateIfV2 {
        slot: slot(&d, Some("gate"), None),
        node_id: id("gate"),
        nodes: ["gate", "keep", "match"]
            .map(|old| (id(old), id(&format!("{old}_2"))))
            .into(),
        locals,
    })
    .unwrap();

    let after = wire(&d);
    assert_eq!(after["body"][0], before["body"][0]);
    let keep = filter("keep_2", "rows", "temp_2");
    let mut matched = join("match_2", "temp_2", "other");
    matched["outputs"] = json!({"table": "joined_2", "unmatched": "unmatched_2"});
    // A schema keeps its identity; only the table it is read from changes.
    matched["inputs"]["keys"]["value"]["value"][0]["value"]["left"]["value"]["schema_id"]
        ["value"] = json!("temp");
    assert_eq!(after["body"][1]["then"][0], keep);
    assert_eq!(after["body"][1]["then"][1], matched);
    assert!(matches!(
        decode_for_run(&d.to_bytes().unwrap()).unwrap(),
        OpenedWorkflow::Editable(_)
    ));
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&d), before);
    d.redo().unwrap();
    assert_eq!(wire(&d), after);
}

#[test]
fn copied_loop_keeps_the_saved_columns_of_its_table_steps() {
    let mut d = open(
        json!([split(), {"kind": "for_each", "id": "each", "items": "parts", "item": "word",
                "body": [filter("keep", "rows", "temp")]}]),
        true,
    );
    let mut item = d
        .editor()
        .document()
        .variables()
        .iter()
        .find(|var| var.id == id("word"))
        .unwrap()
        .clone();
    (item.id, item.name) = (id("word_2"), "word 2".into());
    d.dispatch(Command::DuplicateForEach {
        slot: slot(&d, Some("each"), None),
        node_id: id("each"),
        nodes: vec![(id("each"), id("each_2")), (id("keep"), id("keep_2"))],
        items: vec![(id("word"), item)],
    })
    .unwrap();
    assert_eq!(
        wire(&d)["body"][2]["body"][0],
        filter("keep_2", "rows", "temp")
    );
}

#[test]
fn redo_replays_plain_loop_and_if_edits_in_the_order_they_were_undone() {
    let mut d = open(
        json!([
            split(),
            trim("plain"),
            {"kind": "for_each", "id": "each", "items": "parts", "item": "word", "body": []},
            gate(json!([trim("inner")]))
        ]),
        true,
    );
    let edits: [fn(&WorkflowDraft) -> Command; 5] = [
        |d| Command::MoveAction {
            slot: slot(d, Some("gate"), None),
            node_id: id("plain"),
        },
        |d| Command::RenameForEachItem {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            node_id: id("each"),
            name: "Part".into(),
        },
        |d| Command::DeleteAction {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            scope: vec![BranchStep {
                parent: id("gate"),
                branch: Branch::Then,
            }],
            node_id: id("inner"),
        },
        |d| Command::DeleteForEach {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            scope: vec![],
            node_id: id("each"),
        },
        |d| Command::DeleteIfV2 {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            scope: vec![],
            node_id: id("gate"),
        },
    ];
    let mut states = vec![wire(&d)];
    for edit in edits {
        let command = edit(&d);
        d.dispatch(command).unwrap();
        states.push(wire(&d));
    }
    for _ in 0..2 {
        assert!(!d.can_redo());
        for state in states.iter().rev().skip(1) {
            d.dispatch(Command::Undo).unwrap();
            assert_eq!(&wire(&d), state);
        }
        for state in states.iter().skip(1) {
            d.redo().unwrap();
            assert_eq!(&wire(&d), state);
        }
        assert_eq!(d.editor().undo_depth(), 5);
    }
    // A new edit starts a new history: nothing older may be replayed over it.
    d.dispatch(Command::Undo).unwrap();
    d.dispatch(Command::DeleteAction {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: vec![],
        node_id: id("plain"),
    })
    .unwrap();
    assert!(!d.can_redo());
}
