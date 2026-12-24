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
        (Locale::En, "would lose its binding"),
        (Locale::Vi, "sẽ không đọc được biến"),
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
