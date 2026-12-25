use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::json;

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

/// Four Trim steps. The second reads what the first one made.
fn open(app: &mut TestAppContext, view: View) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let typed = json!({"kind":"literal","value":{"type":"Text","value":" a "}});
    let step = |id: &str, text: &serde_json::Value, made: &str| {
        json!({"id":id,"kind":"action","action":"text.trim","version":1,
            "inputs":{"text":text},"outputs":{"text":made}})
    };
    let made = |id: &str| json!({"id":id,"name":id,"type":"Text","scope":"local"});
    let first = json!({"kind":"variable","id":"one"});
    let wire = json!({
        "schema_version":1,"workflow_id":"steps","name":"Steps","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[made("one"),made("two"),made("three"),made("four")],
        "body":[step("a",&typed,"one"),step("b",&first,"two"),
            step("c",&typed,"three"),step("d",&typed,"four")]
    });
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable fixture");
    };
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(1000.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        let mut draft = Draft::new(flow);
        draft.view = view;
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    settle(cx);
    (studio, cx)
}

fn body(studio: &Entity<Studio>, cx: &VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let nodes = draft.document().body().iter();
        nodes.map(|node| node.id().as_str().to_owned()).collect()
    })
}

fn chosen(studio: &Entity<Studio>, cx: &VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let nodes = draft.document().body().iter();
        let nodes = nodes.filter(|node| draft.step_selected(node.id()));
        nodes.map(|node| node.id().as_str().to_owned()).collect()
    })
}

fn undos(studio: &Entity<Studio>, cx: &VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().undo_depth()
    })
}

fn card(studio: &Entity<Studio>, cx: &VisualTestContext, id: &str) -> Point<Pixels> {
    studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        controls[&format!("node-{id}")].bounds.get().center()
    })
}

fn press(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str, held: Modifiers) {
    let at = card(studio, cx, id);
    cx.simulate_click(at, held);
    settle(cx);
}

fn status(studio: &Entity<Studio>, cx: &VisualTestContext) -> (String, bool) {
    studio.read_with(cx, |s, _| (s.status_text().to_string(), s.error))
}

#[gpui::test]
fn a_group_is_copied_cut_pasted_and_removed_with_one_undo_each(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    press(&studio, cx, "a", Modifiers::default());
    press(&studio, cx, "b", Modifiers::shift());
    assert_eq!(chosen(&studio, cx), ["a", "b"]);

    keys(cx, "ctrl-c");
    assert_eq!(undos(&studio, cx), 0, "a copy changes nothing");
    press(&studio, cx, "d", Modifiers::default());
    keys(cx, "ctrl-v");
    let after = body(&studio, cx);
    assert_eq!(after[..4], ["a", "b", "c", "d"]);
    assert_eq!(after.len(), 6);
    assert_eq!(chosen(&studio, cx), after[4..], "the copies are chosen");
    assert_eq!(undos(&studio, cx), 1);
    // The second copy reads the first copy, not the step it came from.
    studio.read_with(cx, |s, _| {
        let bytes = s.document.editable().unwrap().workflow_bytes();
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let body = &wire["body"];
        assert_eq!(body[5]["inputs"]["text"]["id"], body[4]["outputs"]["text"]);
        assert_ne!(body[4]["outputs"]["text"], "one");
    });
    keys(cx, "ctrl-z");
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);

    press(&studio, cx, "a", Modifiers::default());
    press(&studio, cx, "b", Modifiers::shift());
    keys(cx, "delete");
    assert_eq!(body(&studio, cx), ["c", "d"]);
    keys(cx, "ctrl-z");
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);

    keys(cx, "ctrl-a");
    assert_eq!(chosen(&studio, cx), ["a", "b", "c", "d"]);
    keys(cx, "ctrl-x");
    assert!(body(&studio, cx).is_empty());
    keys(cx, "ctrl-v");
    assert_eq!(body(&studio, cx).len(), 4);
    keys(cx, "ctrl-z ctrl-z");
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);
}

#[gpui::test]
fn a_group_moves_as_one_and_a_refusal_changes_nothing(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Steps);
    press(&studio, cx, "c", Modifiers::default());
    press(&studio, cx, "d", Modifiers::control());
    keys(cx, "alt-up");
    assert_eq!(body(&studio, cx), ["a", "c", "d", "b"]);
    assert_eq!(chosen(&studio, cx), ["c", "d"], "the group stays chosen");
    assert_eq!(undos(&studio, cx), 1);
    keys(cx, "ctrl-d");
    assert_eq!(body(&studio, cx).len(), 6);
    keys(cx, "ctrl-z ctrl-z");
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);

    // Step b needs what step a makes, so a cannot go without it.
    press(&studio, cx, "a", Modifiers::default());
    press(&studio, cx, "c", Modifiers::control());
    let before = undos(&studio, cx);
    keys(cx, "delete");
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"], "not even step c");
    assert_eq!(undos(&studio, cx), before);
    let (words, error) = status(&studio, cx);
    assert!(error && words.contains("one"), "{words}");
}

#[gpui::test]
fn the_menu_of_a_card_keeps_a_group_and_names_its_keys(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    press(&studio, cx, "c", Modifiers::default());
    press(&studio, cx, "d", Modifiers::shift());
    let menu = |cx: &mut VisualTestContext, id: &str| {
        let at = card(&studio, cx, id);
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        settle(cx);
    };
    menu(cx, "c");
    assert_eq!(chosen(&studio, cx), ["c", "d"]);
    for id in [
        "edit.step",
        "edit.show-data",
        "edit.copy",
        "edit.cut",
        "edit.paste",
        "edit.duplicate",
        "edit.move_up",
        "edit.move_down",
        "edit.delete",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    let delete = cx.debug_bounds("edit.delete").unwrap().center();
    cx.simulate_click(delete, Modifiers::default());
    settle(cx);
    assert_eq!(body(&studio, cx), ["a", "b"]);
    keys(cx, "ctrl-z");

    menu(cx, "a");
    assert_eq!(chosen(&studio, cx), ["a"], "another card is chosen alone");
    keys(cx, "escape");
}

#[gpui::test]
fn a_double_click_or_enter_opens_the_form_of_the_step(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    let at = card(&studio, cx, "c");
    for count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count: count,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            click_count: count,
            ..Default::default()
        });
        settle(cx);
        assert_eq!(chosen(&studio, cx), ["c"]);
        let form = studio.read_with(cx, |s, _| s.picker.is_some());
        assert_eq!(form, count == 2, "one click only chooses");
    }
    keys(cx, "escape");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    // A card takes Enter like any button: when the key comes up again.
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
    assert_eq!(undos(&studio, cx), 0);
}

#[gpui::test]
fn a_dragged_card_of_a_group_takes_the_group_along(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    press(&studio, cx, "c", Modifiers::default());
    press(&studio, cx, "d", Modifiers::shift());
    let from = card(&studio, cx, "c");
    let to = studio.read_with(cx, |s, _| {
        let first = s.document.editable().unwrap().root().target(0).key();
        s.canvas_controls.borrow()[&first].bounds.get().center()
    });
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for at in [
        from + point(px(2.), px(0.)),
        from + point(px(9.), px(9.)),
        to,
    ] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
        settle(cx);
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    settle(cx);
    assert_eq!(body(&studio, cx), ["c", "d", "a", "b"]);
    assert_eq!(undos(&studio, cx), 1);
    keys(cx, "ctrl-z");
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>, held: Modifiers) {
    cx.simulate_mouse_down(from, MouseButton::Left, held);
    settle(cx);
    let half = from + (to - from) * 0.5;
    for at in [half, to] {
        cx.simulate_mouse_move(at, MouseButton::Left, held);
        settle(cx);
    }
}

#[gpui::test]
fn a_box_from_an_empty_place_chooses_the_steps_it_touches(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    let (b, c) = (card(&studio, cx, "b"), card(&studio, cx, "c"));
    let left = b - point(px(260.), px(10.));
    drag(cx, left, c, Modifiers::default());
    assert_eq!(chosen(&studio, cx), ["b", "c"]);
    keys(cx, "escape");
    assert!(chosen(&studio, cx).is_empty(), "Escape gives it up");
    cx.simulate_mouse_up(c, MouseButton::Left, Modifiers::default());
    settle(cx);
    assert!(chosen(&studio, cx).is_empty());

    drag(cx, left, c, Modifiers::default());
    cx.simulate_mouse_up(c, MouseButton::Left, Modifiers::default());
    settle(cx);
    assert_eq!(chosen(&studio, cx), ["b", "c"]);
    assert_eq!(undos(&studio, cx), 0);
    // Two pixels are a click with an unsteady hand.
    let near = left + point(px(2.), px(0.));
    drag(cx, left, near, Modifiers::default());
    cx.simulate_mouse_up(near, MouseButton::Left, Modifiers::default());
    settle(cx);
    assert!(
        chosen(&studio, cx).is_empty(),
        "a click there chooses nothing"
    );

    press(&studio, cx, "a", Modifiers::default());
    drag(cx, left, c, Modifiers::control());
    cx.simulate_mouse_up(c, MouseButton::Left, Modifiers::control());
    settle(cx);
    assert_eq!(chosen(&studio, cx), ["a", "b", "c"]);
    keys(cx, "delete");
    assert_eq!(body(&studio, cx), ["d"]);
}

#[gpui::test]
fn a_step_is_renamed_where_its_name_stands(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    let named = |cx: &VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let node = draft.selected_node().unwrap();
            draft.localized_title(node, Locale::En).to_owned()
        })
    };
    press(&studio, cx, "c", Modifiers::default());
    let plain = named(cx);
    keys(cx, "f2");
    assert!(cx.debug_bounds("step-name").is_some());
    // These are keys of the canvas; here they are letters and an edit of text.
    cx.simulate_input("a file");
    keys(cx, "backspace delete ctrl-a ctrl-c");
    assert_eq!(body(&studio, cx).len(), 4);
    cx.simulate_input("Find late orders");
    keys(cx, "enter");
    assert!(cx.debug_bounds("step-name").is_none());
    assert_eq!(named(cx), "Find late orders");
    assert_eq!(undos(&studio, cx), 1);

    keys(cx, "f2");
    cx.simulate_input("Never mind");
    keys(cx, "escape");
    assert_eq!(named(cx), "Find late orders");
    keys(cx, "ctrl-z");
    assert_eq!(named(cx), plain);
    keys(cx, "ctrl-shift-z");
    assert_eq!(named(cx), "Find late orders");
}

fn right_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    settle(cx);
}

#[gpui::test]
fn the_menu_of_the_line_pastes_and_adds_there(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    press(&studio, cx, "d", Modifiers::default());
    keys(cx, "ctrl-c");
    let gap = studio.read_with(cx, |s, _| {
        let slot = s.document.editable().unwrap().root().target(2).slot;
        let controls = s.canvas_controls.borrow();
        let mut controls = controls.values();
        let gap = controls.find(|one| one.target.as_ref().is_some_and(|t| t.slot == slot));
        gap.unwrap().clone()
    });
    right_click(cx, gap.bounds.get().center());
    assert!(cx.debug_bounds("place-menu").is_some());
    assert!(
        cx.debug_bounds("edit.select-all").is_none(),
        "only this place"
    );
    let paste = cx.debug_bounds("edit.paste").unwrap().center();
    cx.simulate_click(paste, Modifiers::default());
    settle(cx);
    let after = body(&studio, cx);
    assert_eq!((after.len(), &*after[1], &*after[3]), (5, "b", "c"));
    keys(cx, "ctrl-z");
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);

    // The same with the keys, and Escape goes back to the line.
    cx.update(|w, c| w.focus(&gap.focus, c));
    settle(cx);
    keys(cx, "shift-f10");
    assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Place)));
    keys(cx, "escape");
    cx.update(|w, _| assert!(gap.focus.is_focused(w)));
    keys(cx, "shift-f10");
    keys(cx, "enter");
    studio.read_with(cx, |s, _| {
        assert!(s.picker.is_some() && s.place_menu.is_none());
    });
}

#[gpui::test]
fn the_menu_of_the_empty_canvas_chooses_every_step(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    let at = card(&studio, cx, "a") - point(px(260.), px(0.));
    right_click(cx, at);
    for id in ["edit.paste", "view.fit"] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    // Nothing was copied, so Paste says so and does nothing.
    let paste = cx.debug_bounds("edit.paste").unwrap().center();
    cx.simulate_click(paste, Modifiers::default());
    settle(cx);
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);
    keys(cx, "end up enter");
    assert_eq!(chosen(&studio, cx), ["a", "b", "c", "d"]);
    // On a card its own menu opens.
    let card = card(&studio, cx, "b");
    right_click(cx, card);
    assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Node)));
}

/// Presses, moves and lets go over the place before the first step or after `id`.
fn drop_at(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str, slot: usize) {
    let from = card(studio, cx, id);
    let to = studio.read_with(cx, |s, _| {
        let gap = s.document.editable().unwrap().root().target(slot).key();
        s.canvas_controls.borrow()[&gap].bounds.get().center()
    });
    drag(cx, from, to, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    settle(cx);
}

#[gpui::test]
fn a_step_that_moves_leaves_the_group_beside_it(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    press(&studio, cx, "a", Modifiers::default());
    press(&studio, cx, "b", Modifiers::shift());
    drop_at(&studio, cx, "d", 0);
    assert_eq!(body(&studio, cx), ["d", "a", "b", "c"]);
    assert_eq!(chosen(&studio, cx), ["d"]);
    keys(cx, "delete");
    assert_eq!(body(&studio, cx), ["a", "b", "c"]);
}

#[gpui::test]
fn a_group_that_stays_where_it_is_says_nothing_of_undo(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    press(&studio, cx, "a", Modifiers::default());
    press(&studio, cx, "b", Modifiers::shift());
    let before = status(&studio, cx);
    drop_at(&studio, cx, "a", 2);
    assert_eq!(body(&studio, cx), ["a", "b", "c", "d"]);
    assert_eq!(undos(&studio, cx), 0);
    assert_eq!(status(&studio, cx), before);
}

/// The name is part of what runs. Kept later it would be an edit that ends the run.
#[gpui::test]
fn a_run_keeps_the_name_that_is_being_written_first(app: &mut TestAppContext) {
    let (studio, cx) = open(app, View::Flowchart);
    press(&studio, cx, "c", Modifiers::default());
    keys(cx, "f2");
    cx.simulate_input("Find late orders");
    settle(cx);
    keys(cx, "ctrl-f5");
    studio.read_with(cx, |s, _| {
        assert!(s.step_name.is_none());
        let draft = s.document.editable().unwrap();
        assert!(draft.has_own_name(&Id::new("c").unwrap()));
        assert_eq!(draft.editor().undo_depth(), 1);
        assert!(s.in_memory.is_some() || s.last_report().is_some());
    });
    for _ in 0..5 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        settle(cx);
    }
    studio.read_with(cx, |s, _| {
        assert!(
            s.in_memory.is_some() || s.last_report().is_some(),
            "the run goes on"
        );
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1);
    });
}

/// open -> gate { yes: [first -> then_last], no: [] } -> tail, on tables.
fn open_branches(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = open(app, View::Flowchart);
    let trim = |id: &str, made: &str| {
        json!({"id":id,"kind":"action","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" a "}}},
            "outputs":{"text":made}})
    };
    let read = |id: &str, made: &str| {
        json!({"id":id,"kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"a.csv"}}},
            "outputs":{"table":made}})
    };
    let tagged = |value: &str| json!({"type":"Text","value":value});
    let save = |id: &str, table: &str, made: &str| {
        let column = json!({"type":"Record","value":{
            "table_id":tagged(table),"provider_id":tagged("synthetic"),
            "schema_id":tagged("orders_schema"),"schema_revision":tagged("schema_1"),
            "column_id":tagged("column_synthetic_0000000000000001:Order number")}});
        let key = json!({"type":"Record","value":{"column":column,"direction":tagged("asc")}});
        json!({"id":id,"kind":"action","action":"data.sort","version":1,
            "inputs":{"table":{"kind":"variable","id":table},
                "columns":{"kind":"literal","value":{"type":"List","value":[key]}}},
            "outputs":{"table":made}})
    };
    let made = |id: &str, ty: &str| json!({"id":id,"name":id,"type":ty,"scope":"local"});
    let wire = json!({
        "schema_version":1,"workflow_id":"steps","name":"Steps","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[made("Orders","DataTable"),made("Shops","DataTable"),
            made("n","DataTable"),made("t","Text"),made("u","Text")],
        "body":[{"kind":"if","version":2,"id":"gate",
            "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
            "then":[read("orders","Orders"),save("save","Orders","n"),trim("x","t")],
            "else":[read("shops","Shops")]},trim("tail","u")]
    });
    // From a file: only that way are the columns of a Sort known.
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("steps.lwflow");
    std::fs::write(&file, serde_json::to_vec(&wire).unwrap()).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.load_file(file, w, c);
        assert!(s.document.editable().is_some());
        w.focus(&s.focus, c);
        c.notify();
    });
    settle(cx);
    (studio, cx)
}

/// How many steps the workflow, Then and Else have, and the last of Else.
fn arms(studio: &Entity<Studio>, cx: &VisualTestContext) -> ([usize; 3], serde_json::Value) {
    studio.read_with(cx, |s, _| {
        let bytes = s.document.editable().unwrap().workflow_bytes();
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let count = |steps: &serde_json::Value| steps.as_array().unwrap().len();
        let gate = wire["body"].as_array().unwrap().iter();
        let gate = gate.clone().find(|one| one["id"] == "gate").unwrap();
        let last = gate["else"].as_array().unwrap().last();
        (
            [
                count(&wire["body"]),
                count(&gate["then"]),
                count(&gate["else"]),
            ],
            last.cloned().unwrap_or_default(),
        )
    })
}

#[gpui::test]
fn steps_are_copied_from_one_branch_to_the_other_and_out(app: &mut TestAppContext) {
    let (studio, cx) = open_branches(app);
    press(&studio, cx, "save", Modifiers::default());
    keys(cx, "ctrl-c");
    press(&studio, cx, "shops", Modifiers::default());
    keys(cx, "ctrl-v");
    let (counts, copy) = arms(&studio, cx);
    assert_eq!(counts, [2, 3, 2], "{:?}", status(&studio, cx));
    // The table of the other branch is not here; the words tell which one is.
    assert_eq!(copy["inputs"]["table"]["id"], "Shops");
    let (words, error) = status(&studio, cx);
    assert!(!error && words.contains("Shops"), "{words}");
    keys(cx, "ctrl-z");

    // From several branches at once, to after the If.
    press(&studio, cx, "x", Modifiers::default());
    press(&studio, cx, "shops", Modifiers::control());
    keys(cx, "ctrl-c");
    press(&studio, cx, "tail", Modifiers::default());
    keys(cx, "ctrl-v");
    assert_eq!(arms(&studio, cx).0, [4, 3, 1], "{:?}", status(&studio, cx));
    keys(cx, "ctrl-z");
    assert_eq!(arms(&studio, cx).0, [2, 3, 1]);

    // Nothing made a table before the If, so nothing is guessed.
    press(&studio, cx, "save", Modifiers::default());
    keys(cx, "ctrl-c");
    press(&studio, cx, "tail", Modifiers::default());
    let before = undos(&studio, cx);
    keys(cx, "ctrl-v");
    assert_eq!(undos(&studio, cx), before);
    let (words, error) = status(&studio, cx);
    assert!(error && words.contains("Orders"), "{words}");
}

#[gpui::test]
fn a_card_is_dragged_into_another_branch_and_not_into_itself(app: &mut TestAppContext) {
    let (studio, cx) = open_branches(app);
    let gap = |studio: &Entity<Studio>, cx: &VisualTestContext, left: &str| {
        studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            let mut controls = controls.values();
            let gap = controls.find(|one| {
                let slot = one.target.as_ref().map(|target| &target.slot);
                slot.is_some_and(|slot| slot.left.as_ref().is_some_and(|id| id.as_str() == left))
            });
            gap.unwrap().bounds.get().center()
        })
    };
    let mut drop = |id: &str, left: &str| {
        let (from, to) = (card(&studio, cx, id), gap(&studio, cx, left));
        drag(cx, from, to, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        settle(cx);
        (arms(&studio, cx).0, undos(&studio, cx))
    };
    assert_eq!(drop("x", "shops"), ([2, 2, 2], 1));
    assert_eq!(drop("tail", "orders"), ([1, 3, 2], 2));
    assert_eq!(drop("gate", "orders"), ([1, 3, 2], 2), "not into itself");
}
