//! Second independent review: loops and table forms where they meet.
use lensweft_editor::{
    workflow::{column_identity::saved::open_for_authoring, decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Branch, BranchStep, Command, EditorSession, Id, Input, InsertionSlot, Node,
    Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn var(name: &str, ty: Scalar) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope: Scope::Local,
    }
}

fn step(node: &str, action: &str, inputs: &[(&str, Input)], output: (&str, &str)) -> Node {
    Node::Action {
        id: id(node),
        action: Action::catalog(
            action,
            1,
            Bindings {
                inputs: inputs
                    .iter()
                    .map(|(k, v)| ((*k).into(), v.clone()))
                    .collect(),
                outputs: [(output.0.into(), id(output.1))].into(),
            },
        )
        .unwrap(),
    }
}

fn text(s: &str) -> Input {
    Input::Text(s.into())
}

fn split() -> Node {
    step(
        "split",
        "text.split",
        &[("text", text("a,b")), ("delimiter", text(","))],
        ("parts", "parts"),
    )
}

fn each(name: &str, item: &str, body: Vec<Node>) -> Node {
    Node::ForEach {
        id: id(name),
        items: id("parts"),
        item: id(item),
        body,
    }
}

/// The second round reads what the end of the first round wrote. The same two
/// steps in the same order are refused when they are written out one by one.
#[test]
fn a_value_whose_proof_the_loop_body_revokes_is_not_readable_in_the_next_round() {
    let read_file = |node: &str| {
        step(
            node,
            "file.read_text",
            &[
                ("path", Input::FilePath("synthetic.txt".into())),
                ("encoding", text("utf-8")),
            ],
            ("text", "note"),
        )
    };
    let trim = |node: &str| {
        step(
            node,
            "text.trim",
            &[("text", Input::Variable(id("note")))],
            ("text", "clean"),
        )
    };
    let first = || {
        step(
            "first",
            "text.trim",
            &[("text", text(" x "))],
            ("text", "note"),
        )
    };
    let vars = || {
        vec![
            var("parts", Scalar::List),
            var("note", Scalar::Text),
            var("clean", Scalar::Text),
            var("word", Scalar::Text),
        ]
    };
    let build = |body| WorkflowDocument::with_variables(id("flow"), 0, body, vars());
    build(vec![split(), first(), trim("t1"), read_file("r1")]).unwrap();
    assert!(
        build(vec![
            split(),
            first(),
            trim("t1"),
            read_file("r1"),
            trim("t2"),
            read_file("r2"),
        ])
        .is_err(),
        "control: two rounds written out are refused"
    );
    assert!(
        build(vec![
            split(),
            first(),
            each("each", "word", vec![trim("t1"), read_file("r1")]),
        ])
        .is_err(),
        "the same two rounds as a loop were accepted"
    );
}

fn loop_slot(d: &WorkflowDraft, levels: usize) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: (0..levels)
            .map(|n| BranchStep {
                parent: id(&format!("each{n}")),
                branch: Branch::Body,
            })
            .collect(),
        left: (levels == 0).then(|| id("split")),
        right: None,
    }
}

/// Every accepted edit must leave a draft that can still be saved.
#[test]
fn an_accepted_step_in_nested_loops_never_makes_the_draft_unsavable() {
    let doc = WorkflowDocument::with_variables(
        id("flow"),
        0,
        vec![split()],
        vec![var("parts", Scalar::List), var("clean", Scalar::Text)],
    )
    .unwrap();
    let mut d = WorkflowDraft::new("Nested", EditorSession::new(doc));
    let mut levels = 0;
    while d
        .dispatch(Command::InsertForEach {
            slot: loop_slot(&d, levels),
            node_id: id(&format!("each{levels}")),
            items: id("parts"),
            item: var(&format!("word{levels}"), Scalar::Text),
        })
        .is_ok()
    {
        levels += 1;
        d.to_bytes().unwrap();
    }
    assert!(levels > 1);
    let Node::Action { action, .. } =
        step("x", "text.trim", &[("text", text(" x "))], ("text", "clean"))
    else {
        unreachable!()
    };
    let result = d.dispatch(Command::InsertAction {
        slot: loop_slot(&d, levels),
        node_id: id("clean_step"),
        action,
    });
    let saved = d.to_bytes();
    assert!(
        saved.is_ok(),
        "levels {levels}, insert {result:?}, save {:?}",
        saved.err()
    );
}

fn filter(source: &str, destination: &str) -> Value {
    json!({
        "kind": "action", "id": "keep", "label": "Giữ hàng", "action": "data.filter", "version": 1,
        "inputs": {
            "table": {"kind": "variable", "id": source},
            "condition": {"kind": "literal", "value": {"type": "JSON", "value": {"all": [{
                "column": {
                    "table_id": source, "provider_id": "p", "schema_id": "s",
                    "schema_revision": "r", "column_id": "c"
                },
                "op": "eq", "text": "x"
            }]}}}
        },
        "outputs": {"table": destination}
    })
}

fn table_file(body: Value) -> Vec<u8> {
    let variables: Vec<_> = [
        ("rows", "DataTable", "input"),
        ("temp", "DataTable", "local"),
        ("kept", "DataTable", "output"),
        ("parts", "List", "local"),
        ("word", "Text", "local"),
    ]
    .into_iter()
    .filter(|v| v.0 != "word" || body.to_string().contains("for_each"))
    .map(|(name, ty, scope)| json!({"id": name, "name": name, "type": ty, "scope": scope}))
    .collect();
    serde_json::to_vec(&json!({
        "schema_version": 1, "workflow_id": "flow", "name": "Tables", "revision": 3,
        "variables": variables, "resources": [], "subflows": [], "body": body,
        "layout": {"positions": {"keep": {"x": 1, "y": 2}}}
    }))
    .unwrap()
}

fn open(bytes: &[u8]) -> OpenedWorkflow {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tables.lwflow");
    std::fs::write(&path, bytes).unwrap();
    open_for_authoring(&path).unwrap()
}

/// Every table form refuses to write over its own source. A saved file with
/// that shape cannot come from the form, so it must stay read-only.
#[test]
fn a_saved_table_step_that_overwrites_its_own_source_stays_read_only() {
    assert!(matches!(
        open(&table_file(json!([filter("rows", "kept")]))),
        OpenedWorkflow::Editable(_)
    ));
    let bytes = table_file(json!([filter("temp", "temp")]));
    match open(&bytes) {
        OpenedWorkflow::ReadOnly(kept) => assert_eq!(kept.original_bytes(), bytes),
        OpenedWorkflow::Editable(_) => panic!("source and destination are both `temp`: editable"),
    }
}

#[test]
fn a_table_step_inside_a_loop_reopens_exactly_and_undo_restores_it() {
    let source = json!({
        "kind": "action", "id": "split", "action": "text.split", "version": 1,
        "inputs": {
            "text": {"kind": "literal", "value": {"type": "Text", "value": "a,b"}},
            "delimiter": {"kind": "literal", "value": {"type": "Text", "value": ","}}
        },
        "outputs": {"parts": "parts"}
    });
    let bytes = table_file(json!([source, {
        "kind": "for_each", "id": "each", "label": "Mỗi mục", "disabled": false,
        "items": "parts", "item": "word", "body": [filter("rows", "kept")]
    }]));
    let OpenedWorkflow::ReadOnly(plain) = decode(&bytes).unwrap() else {
        panic!("generic open must not admit a table step inside a loop")
    };
    assert_eq!(plain.original_bytes(), bytes);
    let OpenedWorkflow::Editable(mut d) = open(&bytes) else {
        panic!("exact table step in a loop")
    };
    let wire = |d: &WorkflowDraft| {
        let mut v: Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
        v["revision"] = json!(3);
        v
    };
    let original: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(wire(&d), original);
    d.dispatch(Command::DeleteAction {
        workflow: id("flow"),
        revision: 3,
        scope: vec![BranchStep {
            parent: id("each"),
            branch: Branch::Body,
        }],
        node_id: id("keep"),
    })
    .unwrap();
    assert_ne!(wire(&d), original);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&d), original);
}
