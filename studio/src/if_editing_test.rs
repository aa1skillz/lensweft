//! Mounted keyboard coverage for typed If subtree editing and saved loop bindings.
use super::*;

fn literal(ty: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}

fn condition(id: &str, test: Value, then_body: Value, else_body: Value) -> Value {
    json!({"kind":"if","version":2,"id":id,"condition":test,"then":then_body,"else":else_body})
}

fn literal_trim(id: &str, output: &str) -> Value {
    json!({"kind":"action","id":id,"action":"text.trim","version":1,
        "inputs":{"text":literal("Text", json!("  value  "))},"outputs":{"text":output}})
}

fn assert_contents(actual: &[u8], expected: &[u8]) {
    // Revision advances on all edits, including Undo and Redo.
    let mut actual: Value = serde_json::from_slice(actual).unwrap();
    let mut expected: Value = serde_json::from_slice(expected).unwrap();
    actual.as_object_mut().unwrap().remove("revision");
    expected.as_object_mut().unwrap().remove("revision");
    assert_eq!(actual, expected);
}

#[gpui::test]
fn if_editing_keyboard_copy_move_delete_undo_redo_save_and_run(app: &mut TestAppContext) {
    let yes = literal("Boolean", json!(true));
    let gate = condition(
        "gate",
        yes.clone(),
        json!([
            split("split", "parts", "one,two"),
            each(
                "loop",
                "parts",
                "item",
                json!([
                    condition(
                        "inside_loop",
                        yes.clone(),
                        json!([trim("trim_then", "item", "last")]),
                        json!([trim("trim_else", "item", "last")])
                    ),
                    trim("peer", "item", "last"),
                ])
            ),
        ]),
        json!([condition(
            "inside_else",
            yes.clone(),
            json!([literal_trim("otherwise", "last")]),
            json!([])
        ),]),
    );
    let mut vars = output();
    vars.as_array_mut()
        .unwrap()
        .extend([list("parts", "Parts"), text("item", "Item")]);
    let raw = wire(
        vars,
        json!([
            literal_trim("before", "last"),
            gate,
            literal_trim("after", "last")
        ]),
    );

    for locale in [Locale::En, Locale::Vi] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edited.lwflow");
        let (studio, cx) = mount(app, &raw, locale, SIZES[2], View::Steps);
        let original = bytes(&studio, cx);
        select(&studio, cx, "gate");
        keys(cx, "shift-f10");
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
        keys(cx, "escape");
        assert_eq!(bytes(&studio, cx), original);

        keys(cx, "alt-home");
        assert_eq!(body(&studio, cx)[0]["id"], "gate");
        keys(cx, "alt-end");
        assert_eq!(body(&studio, cx)[2]["id"], "gate");
        let last = bytes(&studio, cx);
        select(&studio, cx, "inside_loop");
        assert_eq!(selected(&studio, cx), "inside_loop");
        tab_to_canvas(&studio, cx, "node-inside_loop");
        keys(cx, "alt-down");
        assert_eq!(
            body(&studio, cx)[2]["then"][1]["body"][1]["id"],
            "inside_loop"
        );
        keys(cx, "ctrl-z");
        assert_contents(&bytes(&studio, cx), &last);
        keys(cx, "ctrl-shift-z");
        let moved = bytes(&studio, cx);
        assert_eq!(
            body(&studio, cx)[2]["then"][1]["body"][1]["id"],
            "inside_loop"
        );

        select(&studio, cx, "gate");
        tab_to_canvas(&studio, cx, "node-gate");
        keys(cx, "shift-f10");
        assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
        let at = studio.read_with(cx, |s, _| {
            let mut entries = s.menu_entries(Menu::Node).into_iter();
            entries.position(|cmd| cmd == palette::Command::Duplicate)
        });
        keys(cx, "home");
        for _ in 0..at.unwrap() {
            keys(cx, "down");
        }
        keys(cx, "enter");
        let copied = bytes(&studio, cx);
        let nodes = body(&studio, cx);
        let copy = &nodes[3];
        let loop_copy = &copy["then"][1];
        let if_copy = &loop_copy["body"][1];
        assert_ne!(copy["id"], "gate");
        assert_ne!(loop_copy["id"], "loop");
        assert_ne!(loop_copy["items"], "parts");
        assert_eq!(loop_copy["items"], copy["then"][0]["outputs"]["parts"]);
        assert_ne!(loop_copy["item"], "item");
        for (arm, original_id) in [("then", "trim_then"), ("else", "trim_else")] {
            assert_ne!(if_copy[arm][0]["id"], original_id);
            assert_eq!(if_copy[arm][0]["inputs"]["text"]["id"], loop_copy["item"]);
        }
        assert_ne!(copy["else"][0]["id"], "inside_else");
        assert_eq!(undo_depth(&studio, cx), 4);
        keys(cx, "ctrl-z");
        assert_contents(&bytes(&studio, cx), &moved);
        keys(cx, "ctrl-shift-z");
        assert_contents(&bytes(&studio, cx), &copied);

        select(&studio, cx, "gate");
        tab_to_canvas(&studio, cx, "node-gate");
        keys(cx, "delete");
        let deleted = bytes(&studio, cx);
        assert_eq!(body(&studio, cx).as_array().unwrap().len(), 3);
        keys(cx, "ctrl-z");
        assert_contents(&bytes(&studio, cx), &copied);
        keys(cx, "ctrl-shift-z");
        assert_contents(&bytes(&studio, cx), &deleted);

        cx.simulate_keystrokes("ctrl-shift-s");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        draw(cx);
        let saved = std::fs::read(&path).unwrap();
        assert_eq!(saved, bytes(&studio, cx));
        assert_eq!(
            Document::open(path)
                .unwrap()
                .editable()
                .unwrap()
                .workflow_bytes(),
            saved
        );
        run(cx);
        let copied_id = Id::new(copy["id"].as_str().unwrap()).unwrap();
        assert_eq!(
            studio.read_with(cx, |s, _| s
                .run_terminal_mark(&copied_id)
                .map(|mark| mark.label(Locale::En))),
            Some("Completed"),
        );
    }
}

#[gpui::test]
fn if_editing_refuses_self_and_names_a_broken_branch_binding(app: &mut TestAppContext) {
    let compare = |id| {
        json!({"kind":"action","id":id,"action":"text.compare","version":1,
        "inputs":{"left":literal("Text",json!("a")), "right":literal("Text",json!("b")),
                  "operator":literal("Text",json!("ne"))},
        "outputs":{"result":"flag"}})
    };
    let producer = condition(
        "producer",
        literal("Boolean", json!(true)),
        json!([compare("a")]),
        json!([compare("b")]),
    );
    let mut consumer = condition(
        "consumer",
        json!({"kind":"variable","id":"flag"}),
        json!([]),
        json!([]),
    );
    consumer["label"] = json!("Consumer");
    let raw = wire(
        json!([{"id":"flag","name":"Decision flag","type":"Boolean","scope":"local"}]),
        json!([producer, consumer]),
    );
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = mount(app, &raw, locale, SIZES[2], View::Steps);
        let original = bytes(&studio, cx);
        select(&studio, cx, "producer");
        assert_eq!(selected(&studio, cx), "producer");
        for command in ["alt-down", "delete"] {
            tab_to_canvas(&studio, cx, "node-producer");
            keys(cx, command);
            assert_eq!(bytes(&studio, cx), original);
            assert_eq!(undo_depth(&studio, cx), 0);
            studio.read_with(cx, |s, _| {
                let Notice::Detail(message) = &s.status else {
                    panic!("{command} did not report a binding refusal");
                };
                assert!(
                    message.contains("Decision flag") && message.contains("Consumer"),
                    "{command}: {message}"
                );
            });
        }
        // A forged drop slot in the source's own branch is refused by the same typed edit.
        studio.update_in(cx, |s, _, _| {
            let d = s.document.editable_mut().unwrap();
            let branch = d.root().nodes[0].branch(Branch::Then).unwrap();
            let slot = d
                .root()
                .branch(&Id::new("producer").unwrap(), Branch::Then, branch)
                .target(0)
                .slot;
            let target = d.action_target().unwrap();
            assert!(!target.accepts_gap(&slot));
            assert!(d.move_action(&target, &slot).is_err());
        });
        assert_eq!(bytes(&studio, cx), original);
    }
}

#[gpui::test]
fn if_editing_single_saved_trim_and_replace_offer_the_lexical_item(app: &mut TestAppContext) {
    let mut replacement = literal_trim("replace", "last");
    replacement["action"] = json!("text.replace");
    replacement["inputs"]["from"] = literal("Text", json!("a"));
    replacement["inputs"]["to"] = literal("Text", json!("b"));
    let mut vars = output();
    vars.as_array_mut().unwrap().extend([
        list("parts", "Parts"),
        text("item", "Item"),
        text("other", "Outside item"),
        json!({"id":"input","name":"Workflow input","type":"Text","scope":"input"}),
    ]);
    let raw = wire(
        vars,
        json!([
            split("split", "parts", "one,two"),
            each("other_loop", "parts", "other", json!([])),
            each(
                "loop",
                "parts",
                "item",
                json!([literal_trim("trim", "last"), replacement])
            ),
        ]),
    );
    for (locale, node, index) in [(Locale::En, "trim", 0), (Locale::Vi, "replace", 1)] {
        let (studio, cx) = mount(app, &raw, locale, SIZES[2], View::Steps);
        // The guide that repairs a step opens one field at a time.
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        tab_to_canvas(&studio, cx, &format!("node-{node}"));
        keys(cx, "enter");
        let original = bytes(&studio, cx);
        let field = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Some(Node::Action { action, .. }) = draft.selected_node() else {
                panic!("action")
            };
            crate::catalog::binding_entry(action)
                .unwrap()
                .fields()
                .position(|field| {
                    field.key == "text" && field.role == lensweft_catalog::Role::Input
                })
                .unwrap()
        });
        tab_to(&studio, cx, "Text source", |s, _| {
            Some(s.file_focus[field].clone())
        });
        keys(cx, "enter");
        let row_focus = |s: &Studio| {
            let Phase::Bindings(form) = &s.picker.as_ref()?.phase else {
                return None;
            };
            form.test_row_focus(0, true)
        };
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("single-field form")
            };
            let choices = form.test_choices(0);
            assert!(
                choices.iter().any(|choice| choice.starts_with("Item ·")),
                "{choices:?}"
            );
            assert!(!choices.iter().any(|choice| choice.contains("Outside item")));
        });
        keys(cx, "alt-b");
        tab_to(&studio, cx, "source data item", |s, _| row_focus(s));
        for _ in 0..3 {
            let is_item = studio.read_with(cx, |s, _| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    unreachable!()
                };
                form.test_choice(0)
                    .is_some_and(|choice| choice.starts_with("Item ·"))
            });
            if is_item {
                break;
            }
            keys(cx, "space");
        }
        tab_to(&studio, cx, "Apply", |s, _| {
            s.picker.as_ref().map(|p| p.submit.clone())
        });
        keys(cx, "enter");
        let actual = body(&studio, cx);
        assert_eq!(actual[2]["body"][index]["inputs"]["text"]["id"], "item");
        assert_eq!(undo_depth(&studio, cx), 1);
        keys(cx, "ctrl-z");
        assert_contents(&bytes(&studio, cx), &original);
    }
}

#[path = "if_editing_review_test.rs"]
mod review;
