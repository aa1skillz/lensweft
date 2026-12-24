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
        cells: vec![],
        body,
    }
}

/// The second round reads what the end of the first round wrote. The same two
/// steps in the same order are refused when they are written out one by one.
#[test]
fn a_value_whose_proof_the_loop_body_revokes_is_not_readable_in_the_next_round() {
    // Text that no run of this version can produce proves nothing.
    let read_file = |node: &str| {
        step(
            node,
            "file.checksum",
            &[("path", Input::FilePath("synthetic.txt".into()))],
            ("sha256", "note"),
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
    let Node::Action { action, .. } = step(
        "x",
        "text.trim",
        &[("text", text(" x "))],
        ("text", "clean"),
    ) else {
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

/// Insert and re-edit a Group in a loop body. Any edit to the draft or schema
/// after Stage makes the open form stale, and refusal changes nothing.
#[test]
fn group_forms_in_a_loop_body_refuse_stale_proof_and_undo_exactly() {
    use lensweft_editor::workflow::column_identity::authoring_provider::{
        ColumnChange, ColumnSpec, GroupingFormStage, GroupingFormTargets, GroupingSavedStage,
        NativeGroupingOperation::Group, SavedTableTarget, SchemaChange,
    };
    use lensweft_editor::workflow::group_join::group::group_v1_fields;
    use std::rc::Rc;

    let table = |name: &str, scope| Variable {
        scope,
        ..var(name, Scalar::DataTable)
    };
    let doc = WorkflowDocument::with_variables(
        id("flow"),
        0,
        vec![split(), each("each", "word", vec![])],
        vec![
            var("parts", Scalar::List),
            var("word", Scalar::Text),
            var("clean", Scalar::Text),
            table("rows", Scope::Input),
            table("kept", Scope::Output),
            table("other", Scope::Local),
        ],
    )
    .unwrap();
    let mut d = WorkflowDraft::new("Group", EditorSession::new(doc));
    let session = Rc::new(());
    let rows = id("rows");
    let spec = |caption: &str| ColumnSpec {
        caption: caption.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    };
    let define = |d: &mut WorkflowDraft| {
        let request = d
            .stage_native_sort_define(&session, &rows, vec![spec("Same"), spec("Same")])
            .unwrap();
        d.apply_native_sort_define(&session, request).unwrap().0
    };
    let gap = |d: &WorkflowDraft| InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: vec![BranchStep {
            parent: id("each"),
            branch: Branch::Body,
        }],
        left: None,
        right: None,
    };
    macro_rules! visit {
        ($owner:expr) => {{
            let visit = $owner
                .begin_grouping_visit(&d, &session, Group, &rows)
                .unwrap();
            let lease = $owner.grouping_lease(&d, &session, &visit).unwrap();
            let keys: Vec<_> = $owner
                .grouping_schema(&d, &session, &visit, &lease)
                .unwrap()
                .text_column_choices()
                .unwrap()
                .iter()
                .map(|c| c.reference().clone())
                .collect();
            (visit, lease, keys)
        }};
    }
    let (kept, other) = (id("kept"), id("other"));
    let mut owner = define(&mut d);
    let (visit, lease, keys) = visit!(owner);
    let slot = gap(&d);
    let staged = owner
        .stage_grouping_form(
            &d,
            &session,
            &visit,
            &lease,
            GroupingFormStage {
                slot: slot.clone(),
                node_id: id("group"),
                targets: GroupingFormTargets::Group {
                    fields: group_v1_fields().unwrap(),
                    destination: &kept,
                    ordered_keys: &keys[..1],
                    count_alias: "n",
                },
            },
        )
        .unwrap();
    owner
        .apply_grouping(&mut d, &session, &visit, &lease, &slot, staged)
        .unwrap();
    assert_eq!(d.editor().undo_depth(), 1);
    let bytes = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = open(&bytes) else {
        panic!("a Group authored in a loop must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);

    drop(owner);
    // "schema" and "draft" change after Stage; "none" is the accepted control.
    for change in ["schema", "draft", "none"] {
        let mut owner = define(&mut d);
        let (visit, lease, keys) = visit!(owner);
        let target = SavedTableTarget {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            node_id: id("group"),
        };
        let staged = owner
            .stage_saved_grouping_controls(
                &d,
                &session,
                &visit,
                &lease,
                GroupingSavedStage {
                    target: target.clone(),
                    selection: GroupingFormTargets::Group {
                        fields: group_v1_fields().unwrap(),
                        destination: &other,
                        ordered_keys: &keys[1..],
                        count_alias: "m",
                    },
                },
            )
            .unwrap();
        if change == "schema" {
            let document = d.editor().document();
            let schema = owner.schema(document, &session, &rows).unwrap();
            let replace = SchemaChange::Replace {
                expected: schema.revision().clone(),
                columns: schema
                    .columns()
                    .iter()
                    .rev()
                    .map(|c| ColumnChange::Keep {
                        id: c.id().clone(),
                        spec: c.spec().clone(),
                    })
                    .collect(),
            };
            owner
                .change_schema(document, &session, &rows, replace)
                .unwrap();
        } else if change == "draft" {
            let Node::Action { action, .. } = step(
                "log",
                "text.trim",
                &[("text", Input::Variable(id("word")))],
                ("text", "clean"),
            ) else {
                unreachable!()
            };
            d.dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    left: Some(id("group")),
                    ..gap(&d)
                },
                node_id: id("log"),
                action,
            })
            .unwrap();
        }
        let before = d.to_bytes().unwrap();
        let body = d.editor().document().body().to_vec();
        let depth = d.editor().undo_depth();
        let result =
            owner.apply_saved_grouping_controls(&mut d, &session, &visit, &lease, &target, staged);
        if change != "none" {
            assert!(result.is_err(), "stale after {change} change");
            assert_eq!(d.to_bytes().unwrap(), before);
            assert_eq!(d.editor().undo_depth(), depth);
        } else {
            result.unwrap();
            assert_eq!(d.editor().undo_depth(), depth + 1);
            assert_ne!(d.editor().document().body(), body);
            d.dispatch(Command::Undo).unwrap();
            assert_eq!(d.editor().document().body(), body);
        }
    }
}

/// A loop over rows needs a table that is there on every way to it, like a
/// table step. Only an input of the workflow needs no earlier step.
#[test]
fn a_loop_over_rows_needs_a_table_that_was_written_before_it() {
    let rows = |table: &str, body: Value| json!({"kind": "for_each", "id": "each", "items": table, "item": "word", "body": body});
    let write = |node: &str| {
        let mut step = filter("rows", "temp");
        step["id"] = json!(node);
        step
    };
    let choose = |then: Value, other: Value| json!({"kind": "if", "id": "if", "condition": {"kind": "literal", "value": {"type": "Boolean", "value": true}}, "then": then, "else": other});
    let none = || json!([]);
    let cases = [
        (true, json!([rows("rows", none()), write("keep")])),
        (true, json!([write("keep"), rows("temp", none())])),
        (
            true,
            json!([
                choose(json!([write("keep")]), json!([write("other")])),
                rows("temp", none())
            ]),
        ),
        (false, json!([rows("temp", none()), write("keep")])),
        (false, json!([rows("temp", json!([write("keep")]))])),
        (
            false,
            json!([choose(json!([write("keep")]), none()), rows("temp", none())]),
        ),
    ];
    for (index, (fine, body)) in cases.into_iter().enumerate() {
        let opened = matches!(open(&table_file(body)), OpenedWorkflow::Editable(_));
        assert_eq!(opened, fine, "{index}");
    }

    let bytes = table_file(json!([write("keep"), rows("temp", none())]));
    let OpenedWorkflow::Editable(mut d) = open(&bytes) else {
        panic!("a loop after its table")
    };
    let slot = InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: vec![],
        left: None,
        right: Some(id("keep")),
    };
    let node_id = id("each");
    let before = d.to_bytes().unwrap();
    assert!(d.dispatch(Command::MoveForEach { slot, node_id }).is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
}
