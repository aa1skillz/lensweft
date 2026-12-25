//! Independent regressions for persisted and mounted If editing.
use super::*;
use lensweft_editor::workflow::{WorkflowDraft, column_identity::saved};

fn editable(raw: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = saved::decode_for_run(raw).unwrap() else {
        panic!("synthetic fixture must open for authoring")
    };
    draft
}

fn reference(id: &str) -> Value {
    json!({"kind":"variable","id":id})
}

fn local(id: &str, ty: &str) -> Value {
    json!({"id":id,"name":id,"type":ty,"scope":"local"})
}

#[test]
fn if_copy_rebinds_saved_sort_column_identity_with_its_internal_table() {
    let tagged = |value| json!({"type":"Text","value":value});
    let sort = |id, source, output| {
        let column = json!({"type":"Record","value":{
            "table_id":tagged(source),
            "provider_id":tagged("synthetic"),
            "schema_id":tagged("orders_schema"),
            "schema_revision":tagged("schema_1"),
            "column_id":tagged("column_synthetic_0000000000000001:Order number")
        }});
        let key = json!({"type":"Record","value":{"column":column,"direction":tagged("asc")}});
        json!({"kind":"action","id":id,"action":"data.sort","version":1,
            "inputs":{"table":reference(source),"columns":literal("List", json!([key]))},
            "outputs":{"table":output}})
    };
    let input = json!({"id":"orders","name":"Orders","type":"DataTable","scope":"input"});
    let raw = wire(
        json!([
            input,
            local("intermediate", "DataTable"),
            local("sorted", "DataTable")
        ]),
        json!([condition(
            "gate",
            literal("Boolean", json!(true)),
            json!([
                sort("first_sort", "orders", "intermediate"),
                sort("last_sort", "intermediate", "sorted")
            ]),
            json!([])
        )]),
    );

    let mut draft = Draft::new(editable(&raw));
    draft.selected = Some(Id::new("gate").unwrap());
    draft
        .duplicate_action(&draft.action_target().unwrap())
        .unwrap();
    let bytes = draft.workflow_bytes();
    let snapshot: Value = serde_json::from_slice(&bytes).unwrap();
    let original = &snapshot["body"][0]["then"];
    let copy = &snapshot["body"][1]["then"];
    let copied_table = &copy[0]["outputs"]["table"];
    assert_ne!(copied_table, "intermediate");
    assert_eq!(copy[0]["inputs"]["table"]["id"], "orders");
    assert_eq!(copy[1]["inputs"]["table"]["id"], *copied_table);

    let token = |action: &Value| {
        action["inputs"]["columns"]["value"]["value"][0]["value"]["column"]["value"].clone()
    };
    let mut expected = token(&original[1]);
    expected["table_id"]["value"] = copied_table.clone();
    assert_eq!(token(&copy[1]), expected);
    assert_eq!(editable(&bytes).to_bytes().unwrap(), bytes);
}

#[gpui::test]
fn if_refusal_keeps_canvas_focus_selection_and_document_in_both_locales(app: &mut TestAppContext) {
    let raw = wire(
        json!([local("flag", "Boolean")]),
        json!([condition("gate", reference("flag"), json!([]), json!([])),]),
    );
    let mut doc: Value = serde_json::from_slice(&raw).unwrap();
    doc["body"].as_array_mut().unwrap().insert(
        0,
        json!({
            "kind":"action","id":"write","action":"text.compare","version":1,
            "inputs":{"left":literal("Text",json!("a")),"right":literal("Text",json!("b")),
                      "operator":literal("Text",json!("ne"))},
            "outputs":{"result":"flag"}
        }),
    );
    doc["body"][1]["label"] = json!("Dependent condition");
    doc["variables"][0]["name"] = json!("Choice flag");
    let raw = serde_json::to_vec(&doc).unwrap();

    for (locale, phrase) in [
        (Locale::En, "from a step before it"),
        (Locale::Vi, "từ một bước ở trước nó"),
    ] {
        let (studio, cx) = mount(app, &raw, locale, SIZES[2], View::Steps);
        let before = bytes(&studio, cx);
        select(&studio, cx, "gate");
        tab_to_canvas(&studio, cx, "node-gate");
        keys(cx, "alt-up");
        assert_eq!(bytes(&studio, cx), before);
        assert_eq!(selected(&studio, cx), "gate");
        assert_eq!(undo_depth(&studio, cx), 0);
        cx.update(|w, c| {
            let studio = studio.read(c);
            assert!(
                studio.canvas_controls.borrow()["node-gate"]
                    .focus
                    .is_focused(w)
            );
            let Notice::Detail(detail) = &studio.status else {
                panic!("binding refusal must explain the dependency");
            };
            assert!(detail.contains(phrase), "{detail}");
            assert!(detail.contains("Dependent condition"), "{detail}");
            assert!(detail.contains("Choice flag"), "{detail}");
        });
    }
}

#[gpui::test]
fn if_delete_from_keyboard_can_be_redone_after_two_undos(app: &mut TestAppContext) {
    let raw = wire(
        output(),
        json!([
            condition(
                "gate",
                literal("Boolean", json!(true)),
                json!([]),
                json!([])
            ),
            literal_trim("ordinary", "last"),
        ]),
    );
    let (studio, cx) = mount(app, &raw, Locale::En, SIZES[2], View::Steps);
    let original = bytes(&studio, cx);
    for (id, key) in [("ordinary", "node-ordinary"), ("gate", "node-gate")] {
        select(&studio, cx, id);
        tab_to_canvas(&studio, cx, key);
        keys(cx, "delete");
    }
    assert_eq!(body(&studio, cx), json!([]));
    keys(cx, "ctrl-z ctrl-z");
    assert_contents(&bytes(&studio, cx), &original);
    keys(cx, "ctrl-shift-z");
    assert_eq!(
        body(&studio, cx).as_array().unwrap().len(),
        1,
        "Redo must replay the first undone edit, preserving the later If redo"
    );
    keys(cx, "ctrl-shift-z");
    assert_eq!(body(&studio, cx), json!([]));
}

#[path = "if_editing_review_model.rs"]
mod model;

fn without_revision(bytes: &[u8]) -> String {
    let document: Value = serde_json::from_slice(bytes).unwrap();
    let wire = std::str::from_utf8(bytes).unwrap();
    let prior = format!("\"revision\": {}", document["revision"]);
    let normalized = wire.replacen(&prior, "\"revision\": 0", 1);
    assert!(normalized.contains("\"revision\": 0"));
    normalized
}

#[test]
fn if_copy_keeps_external_condition_and_remaps_conditions_in_both_copied_arms() {
    let compare = |id| {
        json!({
            "kind":"action","id":id,"action":"text.compare","version":1,
            "inputs":{"left":literal("Text",json!("a")),"right":literal("Text",json!("b")),
                      "operator":literal("Text",json!("ne"))},
            "outputs":{"result":"private_flag"}
        })
    };
    let branch = |suffix: &str| {
        json!([
            compare(format!("write_{suffix}")),
            condition(
                &format!("read_{suffix}"),
                reference("private_flag"),
                json!([]),
                json!([])
            )
        ])
    };
    let raw = wire(
        json!([
            local("private_flag", "Boolean"),
            {"id":"external","name":"Input flag","type":"Boolean","scope":"input"}
        ]),
        json!([condition(
            "gate",
            reference("external"),
            branch("then"),
            branch("else")
        )]),
    );
    let mut draft = Draft::new(editable(&raw));
    let before = draft.workflow_bytes();
    draft.selected = Some(Id::new("gate").unwrap());
    draft
        .duplicate_action(&draft.action_target().unwrap())
        .unwrap();
    let after = draft.workflow_bytes();
    let snapshot: Value = serde_json::from_slice(&after).unwrap();
    let copy = &snapshot["body"][1];
    let flag = &copy["then"][0]["outputs"]["result"];
    assert_ne!(flag, "private_flag");
    assert_eq!(copy["condition"], reference("external"));
    for arm in ["then", "else"] {
        assert_eq!(copy[arm][0]["outputs"]["result"], *flag);
        assert_eq!(copy[arm][1]["condition"]["id"], *flag);
    }
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.undo().unwrap();
    assert_eq!(
        without_revision(&draft.workflow_bytes()),
        without_revision(&before)
    );
    draft.redo_if_edit().unwrap();
    assert_eq!(
        without_revision(&draft.workflow_bytes()),
        without_revision(&after)
    );
    assert_eq!(
        editable(&draft.workflow_bytes()).to_bytes().unwrap(),
        draft.workflow_bytes()
    );
}

#[test]
fn if_and_loop_refuse_moves_into_their_own_branches_only() {
    let raw = wire(
        json!([list("parts", "Parts"), text("item", "Item")]),
        json!([
            split("source", "parts", "one,two"),
            each(
                "repeat",
                "parts",
                "item",
                json!([
                    condition(
                        "legacy",
                        literal("Boolean", json!(true)),
                        json!([]),
                        json!([])
                    ),
                    condition(
                        "typed",
                        literal("Boolean", json!(true)),
                        json!([]),
                        json!([])
                    )
                ])
            ),
        ]),
    );
    let mut wire: Value = serde_json::from_slice(&raw).unwrap();
    wire["body"][1]["body"][0]
        .as_object_mut()
        .unwrap()
        .remove("version");
    let mut draft = Draft::new(editable(&serde_json::to_vec(&wire).unwrap()));
    let before = draft.workflow_bytes();
    let repeat = Id::new("repeat").unwrap();
    let typed = Id::new("typed").unwrap();
    let legacy = Id::new("legacy").unwrap();

    let root = draft.root();
    let loop_node = &root.nodes[1];
    let loop_scope = root.branch(
        &repeat,
        Branch::Body,
        loop_node.branch(Branch::Body).unwrap(),
    );
    let own_branch = loop_scope.branch(&typed, Branch::Then, &[]).target(0).slot;
    let root_slot = root.target(0).slot;

    for (id, slot) in [(&repeat, &own_branch), (&typed, &own_branch)] {
        draft.selected = Some(id.clone());
        let target = draft.action_target().unwrap();
        assert!(!target.accepts_gap(slot));
        assert!(draft.move_action(&target, slot).is_err());
        assert_eq!(draft.selected.as_ref(), Some(id));
        assert_eq!(draft.workflow_bytes(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
    assert!(draft.action_target_for(&legacy).is_none());

    // Out of the loop it goes, with one Undo.
    let target = draft.action_target().unwrap();
    assert!(target.accepts_gap(&root_slot));
    draft.move_action(&target, &root_slot).unwrap();
    assert_eq!(draft.document().body()[0].id(), &typed);
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[gpui::test]
fn moved_if_runs_the_visible_branch_in_its_new_position(app: &mut TestAppContext) {
    use lensweft_runtime::runtime_v1::{Event, Request, Terminal, Value as RunValue};
    use lensweft_wait::{Deadline, StopSignal};
    use sha2::{Digest, Sha256};
    use std::time::Duration;

    let mut sibling = literal_trim("sibling", "last");
    sibling["inputs"]["text"] = literal("Text", json!("  before the If  "));
    let mut taken = literal_trim("taken", "last");
    taken["inputs"]["text"] = literal("Text", json!("  selected branch  "));
    let raw = wire(
        output(),
        json!([
            condition(
                "gate",
                literal("Boolean", json!(false)),
                json!([literal_trim("skipped", "last")]),
                json!([taken])
            ),
            sibling,
        ]),
    );
    let (studio, cx) = mount(app, &raw, Locale::Vi, SIZES[2], View::Steps);
    select(&studio, cx, "gate");
    tab_to_canvas(&studio, cx, "node-gate");
    keys(cx, "alt-down");
    assert_eq!(body(&studio, cx)[0]["id"], "sibling");
    assert_eq!(body(&studio, cx)[1]["id"], "gate");
    studio.read_with(cx, |studio, _| {
        let rows = studio.canvas_controls.borrow();
        let sibling = &rows["node-sibling"];
        let gate = &rows["node-gate"];
        assert!(sibling.drawn && gate.drawn);
        assert!(sibling.bounds.get().top() < gate.bounds.get().top());
    });
    assert_eq!(undo_depth(&studio, cx), 1);

    let bytes = bytes(&studio, cx);
    let loaded = editable(&bytes);
    let doc = loaded.editor().document();
    let stop = StopSignal::default();
    let report = lensweft_runtime::runtime_v1::run(Request {
        workflow: &bytes,
        workflow_id: doc.id(),
        revision: doc.revision(),
        revision_hash: Sha256::digest(&bytes).into(),
        generation: 1,
        inputs: &Default::default(),
        control: &stop.control(),
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(&report.outputs[..], [(id, RunValue::Text(value))]
        if id.as_str() == "last" && value == "selected branch"));
    assert!(
        report
            .events
            .iter()
            .all(|Event { node, .. }| node.as_str() != "skipped")
    );
    run(cx);
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .run_terminal_mark(&Id::new("taken").unwrap())
            .map(|mark| mark.label(Locale::En))),
        Some("Completed")
    );
}
