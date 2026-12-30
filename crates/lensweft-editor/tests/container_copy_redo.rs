//! Copies of saved table steps inside a container, and Redo across edit kinds.
use lensweft_editor::{
    workflow::{column_identity::saved::decode_for_run, OpenedWorkflow, WorkflowDraft},
    Branch, BranchStep, Command, EditError, Id, InsertionSlot, Variable,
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
        ("limit", "Integer", "input"),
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

/// A Filter of version 2 whose one rule reads a variable, next to a typed value
/// that is the same text.
fn typed_filter(node: &str, variable: &str, destination: &str) -> Value {
    json!({
        "kind": "action", "id": node, "action": "data.filter", "version": 2,
        "inputs": {"table": table("rows"), "condition": literal("JSON", json!({
            "match": "all", "rows": "keep", "rules": [{
                "column": {"table_id": "rows", "provider_id": "p", "schema_id": "s",
                           "schema_revision": "r", "column_id": "c"},
                "compare": {"kind": "text", "ignore_case": false},
                "op": "one_of",
                "values": [{"kind": "literal", "value": "clean"},
                           {"kind": "variable", "id": variable}]
            }]
        }))},
        "outputs": {"table": destination}
    })
}

fn try_copy_gate(
    d: &mut WorkflowDraft,
    nodes: &[&str],
    next: Option<&str>,
) -> Result<Vec<String>, EditError> {
    let declared = d.editor().container_copy_declarations(&id("gate")).unwrap();
    let locals: Vec<_> = declared
        .into_iter()
        .map(|old| {
            let name = format!("{}_2", old.id.as_str());
            let fresh = Variable {
                id: id(&name),
                name,
                ..old.clone()
            };
            (old.id.clone(), fresh)
        })
        .collect();
    let private = locals.iter().map(|(old, _)| old.as_str().into()).collect();
    d.dispatch(Command::DuplicateIfV2 {
        slot: slot(d, Some("gate"), next),
        node_id: id("gate"),
        nodes: nodes
            .iter()
            .map(|old| (id(old), id(&format!("{old}_2"))))
            .collect(),
        locals,
    })?;
    Ok(private)
}

fn copy_gate(d: &mut WorkflowDraft, nodes: &[&str], next: Option<&str>) -> Vec<String> {
    try_copy_gate(d, nodes, next).unwrap()
}

fn undo_and_redo(d: &mut WorkflowDraft, before: &Value) {
    let after = wire(d);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(&wire(d), before);
    d.redo().unwrap();
    assert_eq!(wire(d), after);
    assert!(matches!(
        decode_for_run(&d.to_bytes().unwrap()).unwrap(),
        OpenedWorkflow::Editable(_)
    ));
}

#[test]
fn a_copied_if_compares_with_its_own_variable() {
    // Both branches write "clean", so reading the old one would be accepted.
    let mut gate = gate(json!([trim("then"), typed_filter("keep", "clean", "temp")]));
    gate["else"] = json!([trim("other_way")]);
    let mut d = open(json!([gate]), false);
    let before = wire(&d);
    let private = copy_gate(&mut d, &["gate", "then", "keep", "other_way"], None);
    assert_eq!(private, ["temp", "clean"]);
    let copy = &wire(&d)["body"][1];
    assert_eq!(copy["then"][0]["outputs"]["text"], "clean_2");
    assert_eq!(copy["then"][1], typed_filter("keep_2", "clean_2", "temp_2"));
    undo_and_redo(&mut d, &before);
}

#[test]
fn a_variable_that_a_later_rule_reads_stays_shared_by_a_copied_if() {
    let mut gate = gate(json!([trim("then")]));
    gate["else"] = json!([trim("other_way")]);
    let mut d = open(json!([gate, typed_filter("keep", "clean", "temp")]), false);
    let before = wire(&d);
    assert!(copy_gate(&mut d, &["gate", "then", "other_way"], Some("keep")).is_empty());
    let after = wire(&d);
    assert_eq!(after["body"][1]["then"][0]["outputs"]["text"], "clean");
    assert_eq!(after["body"][2], typed_filter("keep", "clean", "temp"));
    undo_and_redo(&mut d, &before);
}

#[test]
fn a_copied_loop_compares_with_its_own_item() {
    let mut d = open(
        json!([split(), {"kind": "for_each", "id": "each", "items": "parts", "item": "word",
                "body": [typed_filter("keep", "word", "temp")]}]),
        true,
    );
    let before = wire(&d);
    let variables = d.editor().document().variables();
    let item = variables.iter().find(|var| var.id == id("word")).unwrap();
    let item = Variable {
        id: id("word_2"),
        name: "word 2".into(),
        ..item.clone()
    };
    d.dispatch(Command::DuplicateForEach {
        slot: slot(&d, Some("each"), None),
        node_id: id("each"),
        nodes: vec![(id("each"), id("each_2")), (id("keep"), id("keep_2"))],
        items: vec![(id("word"), item)],
    })
    .unwrap();
    assert_eq!(
        wire(&d)["body"][2]["body"][0],
        typed_filter("keep_2", "word_2", "temp")
    );
    undo_and_redo(&mut d, &before);
}

/// Map columns of version 2 that puts a variable into a text and calculates
/// with another one, next to a typed text that is the name of the first.
fn listed_columns(node: &str, [word, number]: [&str; 2], destination: &str) -> Value {
    let column = json!({"table_id": "rows", "provider_id": "p", "schema_id": "s",
        "schema_revision": "r", "column_id": "c"});
    let compare = json!({"kind": "number", "decimal": ".", "group": ""});
    json!({
        "kind": "action", "id": node, "action": "data.map_columns", "version": 2,
        "inputs": {"table": table("rows"), "options": literal("JSON", json!({
            "others": "keep", "unfit": "refuse", "columns": [
                {"name": "Label", "value": {"kind": "text", "parts": [
                    {"kind": "literal", "value": "word"},
                    {"kind": "variable", "id": word},
                    {"kind": "cell", "column": column}]}},
                {"name": "More", "value": {"kind": "calculation",
                    "left": {"kind": "cell", "column": column, "compare": compare},
                    "operator": "add",
                    "right": {"kind": "variable", "id": number},
                    "decimals": ""}}]}))},
        "outputs": {"table": destination}
    })
}

#[test]
fn copied_columns_are_made_from_the_item_of_the_copy() {
    let step = |node, word| listed_columns(node, [word, "limit"], "temp");
    let mut d = open(
        json!([split(), {"kind": "for_each", "id": "each", "items": "parts", "item": "word",
                "body": [step("keep", "word")]}]),
        true,
    );
    let before = wire(&d);
    let variables = d.editor().document().variables();
    let item = variables.iter().find(|var| var.id == id("word")).unwrap();
    let item = Variable {
        id: id("word_2"),
        name: "word 2".into(),
        ..item.clone()
    };
    d.dispatch(Command::DuplicateForEach {
        slot: slot(&d, Some("each"), None),
        node_id: id("each"),
        nodes: vec![(id("each"), id("each_2")), (id("keep"), id("keep_2"))],
        items: vec![(id("word"), item)],
    })
    .unwrap();
    assert_eq!(wire(&d)["body"][2]["body"][0], step("keep_2", "word_2"));
    undo_and_redo(&mut d, &before);
}

#[test]
fn copied_columns_are_made_from_the_variable_of_a_copied_if() {
    let step = |node, word, to| listed_columns(node, [word, "limit"], to);
    let mut gate = gate(json!([trim("then"), step("keep", "clean", "temp")]));
    gate["else"] = json!([trim("other_way")]);
    let mut d = open(json!([gate]), false);
    let before = wire(&d);
    copy_gate(&mut d, &["gate", "then", "keep", "other_way"], None);
    let copy = &wire(&d)["body"][1];
    assert_eq!(copy["then"][1], step("keep_2", "clean_2", "temp_2"));
    undo_and_redo(&mut d, &before);
}

/// Text format of version 2 with a variable next to a typed text that is the
/// name of that variable.
fn letter(node: &str, word: &str, destination: &str) -> Value {
    json!({
        "kind": "action", "id": node, "action": "text.format", "version": 2,
        "inputs": {"pieces": literal("JSON", json!({"pieces": [
            {"kind": "typed", "text": "word"},
            {"kind": "text", "id": word},
            {"kind": "number", "id": "limit"}]}))},
        "outputs": {"text": destination}
    })
}

/// Lookup of version 2 with a variable next to a typed text that is the name of
/// that variable.
fn lookup(node: &str, word: &str, destination: &str) -> Value {
    let column = json!({"table_id": "rows", "provider_id": "p", "schema_id": "s",
        "schema_revision": "r", "column_id": "c"});
    let rule = |value: Value| {
        json!({"column": column, "compare": {"kind": "text", "ignore_case": false},
            "op": "eq", "values": [value]})
    };
    json!({
        "kind": "action", "id": node, "action": "data.lookup", "version": 2,
        "inputs": {"table": table("rows"), "options": literal("JSON", json!({
            "match": "any", "result": column, "no_row": {"kind": "refuse"}, "several": "first",
            "rules": [rule(json!({"kind": "variable", "id": word})),
                rule(json!({"kind": "literal", "value": "word"}))]}))},
        "outputs": {"value": destination}
    })
}

#[test]
fn a_copied_text_or_lookup_is_made_from_the_item_of_the_copy() {
    copies_with_its_item(letter);
    copies_with_its_item(lookup);
}

fn copies_with_its_item(step: fn(&str, &str, &str) -> Value) {
    let mut d = open(
        json!([split(), {"kind": "for_each", "id": "each", "items": "parts", "item": "word",
                "body": [step("keep", "word", "clean")]}]),
        true,
    );
    let before = wire(&d);
    let variables = d.editor().document().variables();
    let item = variables.iter().find(|var| var.id == id("word")).unwrap();
    let item = Variable {
        id: id("word_2"),
        name: "word 2".into(),
        ..item.clone()
    };
    d.dispatch(Command::DuplicateForEach {
        slot: slot(&d, Some("each"), None),
        node_id: id("each"),
        nodes: vec![(id("each"), id("each_2")), (id("keep"), id("keep_2"))],
        items: vec![(id("word"), item)],
    })
    .unwrap();
    let copy = &wire(&d)["body"][2]["body"][0];
    assert_eq!(copy, &step("keep_2", "word_2", "clean"));
    undo_and_redo(&mut d, &before);
}

#[test]
fn a_copy_that_no_longer_fits_its_settings_is_refused() {
    let flow = |length: usize| {
        let mut step = typed_filter("own", "clean", "joined");
        step["inputs"]["table"] = table("temp");
        let condition = &mut step["inputs"]["condition"]["value"]["value"];
        condition["rules"][0]["column"]["table_id"] = json!("temp");
        let values: Vec<_> = (0..length.div_ceil(1000))
            .map(|n| "x".repeat((length - n * 1000).min(1000)))
            .map(|text| json!({"kind": "literal", "value": text}))
            .collect();
        condition["rules"][0]["values"] = json!(values);
        json!([gate(json!([filter("keep", "rows", "temp"), step]))])
    };
    // The longest settings that still open; the copy adds two letters.
    let opens = |length: &usize| {
        let mut wire = wire(&open(flow(1), false));
        wire["body"] = flow(*length);
        let bytes = serde_json::to_vec(&wire).unwrap();
        matches!(decode_for_run(&bytes), Ok(OpenedWorkflow::Editable(_)))
    };
    let (mut fits, mut over) = (1, 64 * 1024);
    assert!(opens(&fits) && !opens(&over));
    while over - fits > 1 {
        let middle = (fits + over) / 2;
        if opens(&middle) {
            fits = middle;
        } else {
            over = middle;
        }
    }
    assert!(fits > 60_000);
    let mut d = open(flow(fits), false);
    let before = wire(&d);
    let refused = try_copy_gate(&mut d, &["gate", "keep", "own"], None);
    assert!(refused.is_err());
    assert_eq!(wire(&d), before);
    let mut d = open(flow(fits - 2), false);
    copy_gate(&mut d, &["gate", "keep", "own"], None);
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

#[test]
fn copied_compare_rebinds_keys_and_values_without_changing_labels() {
    let col = |table: &str, name: &str| json!({"table_id":table,"provider_id":"p","schema_id":"s","schema_revision":"r","column_id":name});
    let rule = json!({"kind":"text","ignore_case":false});
    let pair = |name: &str| json!({"left":col("temp",name),"right":col("other",name),"compare":{"left":rule,"right":rule,"ignore_spaces":false}});
    let mut amount = pair("amount");
    amount["label"] = json!("temp");
    amount["left_name"] = json!("first");
    amount["right_name"] = json!("second");
    let options = json!({"pairs":[pair("invoice")],"values":[amount],"rows":"different",
        "status":{"name":"reason","only_left":"A","only_right":"B","same":"same"}});
    let compare = json!({"kind":"action","id":"compare","action":"data.join","version":3,
        "inputs":{"left":table("temp"),"right":table("other"),"options":literal("JSON",options)},
        "outputs":{"table":"joined"}});
    let mut d = open(
        json!([gate(json!([filter("keep", "rows", "temp"), compare]))]),
        false,
    );
    copy_gate(&mut d, &["gate", "keep", "compare"], None);
    let after = wire(&d);
    let copy = &after["body"][1]["then"][1];
    assert_eq!(copy["outputs"]["table"], "joined_2");
    assert_eq!(copy["inputs"]["left"]["id"], "temp_2");
    let options = &copy["inputs"]["options"]["value"]["value"];
    for list in ["pairs", "values"] {
        assert_eq!(options[list][0]["left"]["table_id"], "temp_2");
        assert_eq!(options[list][0]["right"]["table_id"], "other");
    }
    assert_eq!(options["values"][0]["label"], "temp");
    d.dispatch(Command::Undo).unwrap();
    d.dispatch(Command::Redo).unwrap();
    assert_eq!(wire(&d), after);
}
