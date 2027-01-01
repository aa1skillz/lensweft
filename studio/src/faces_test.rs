//! The canvas keeps its picture while nothing on it changes, and what is far from
//! the window is still there for the keyboard and for a screen reader.
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::Id;
use lensweft_editor::workflow::{OpenedWorkflow, column_identity::saved::decode_for_run};
use serde_json::json;
use std::time::Duration;

const STEPS: usize = 40;

/// Steps one below the other, most of them far from the window.
fn mount(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    let step = |at: usize| {
        json!({"id": format!("trim_{at}"), "kind": "action", "action": "text.trim", "version": 1,
            "label": format!("Trim {at}"), "outputs": {"text": "text"},
            "inputs": {"text": {"kind": "literal", "value": {"type": "Text", "value": " a "}}}})
    };
    let wire = json!({
        "schema_version": 1, "workflow_id": "long", "name": "Long", "revision": 0,
        "variables": [{"id": "text", "name": "Text", "type": "Text", "scope": "output"}],
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": (0..STEPS).map(step).collect::<Vec<_>>(),
    });
    let OpenedWorkflow::Editable(flow) = decode_for_run(wire.to_string().as_bytes()).unwrap()
    else {
        panic!("the workflow can be edited")
    };
    mount_draft(app, Draft::new(flow))
}

fn mount_draft(app: &mut TestAppContext, draft: Draft) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1366.), px(768.)));
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        s.locale = Locale::En;
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    rest(cx);
    (studio, cx)
}

/// Let Studio settle without forcing GPUI to discard its cached views.
fn rest(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        cx.update(|w, c| w.simulate_next_frame(c));
        cx.update(|w, c| w.draw(c).clear(c));
    }
    cx.run_until_parked();
}

fn choose(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str) {
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new(step).unwrap());
        c.notify();
    });
}

fn pictures(studio: &Entity<Studio>, cx: &VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| s.faces.pictures.get())
}

fn focused(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|w, c| {
        let controls = studio.read(c).canvas_controls.borrow();
        let mut keys = controls.iter();
        keys.find_map(|(key, control)| control.focus.is_focused(w).then(|| key.clone()))
    })
}

#[gpui::test]
fn the_pointer_over_a_panel_leaves_the_canvas_alone(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    choose(&studio, cx, "trim_3");
    rest(cx);
    // Properties: over Actions the canvas shows where an action would go.
    let edge = studio.read_with(cx, |s, _| s.clear_view().right());
    assert!(edge < px(1_200.), "{edge:?}");
    let over = |at: usize| point(px(1_220. + at as f32 * 4.), px(120. + at as f32 * 15.));
    cx.simulate_mouse_move(over(0), None, Default::default());
    rest(cx);
    let before = pictures(&studio, cx);
    for at in 1..30 {
        // Too quick for a tip, which GPUI draws together with everything.
        cx.simulate_mouse_move(over(at), None, Default::default());
        cx.run_until_parked();
        cx.update(|w, c| w.simulate_next_frame(c));
        cx.update(|w, c| w.draw(c).clear(c));
    }
    assert_eq!(pictures(&studio, cx), before);
    let card = cx
        .debug_bounds("flowchart-title-trim_0")
        .expect("a card in the kept picture");
    // It still answers the pointer.
    cx.simulate_click(card.center(), Default::default());
    rest(cx);
    let chosen = studio.read_with(cx, |s, _| s.document.editable().unwrap().selected.clone());
    assert_eq!(chosen.unwrap().as_str(), "trim_0");
    assert!(pictures(&studio, cx) > before);
}

#[gpui::test]
fn whatever_changes_studio_draws_the_canvas_again(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let mut before = pictures(&studio, cx);
    let mut drawn = |what: &str, cx: &mut VisualTestContext| {
        rest(cx);
        let now = pictures(&studio, cx);
        assert!(now > before, "{what}");
        before = now;
    };
    studio.update(cx, |s, c| {
        s.apply_theme(!s.dark, c);
        c.notify();
    });
    drawn("the theme", cx);
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        c.notify();
    });
    drawn("the language", cx);
    choose(&studio, cx, "trim_0");
    drawn("the choice", cx);
    studio.update_in(cx, |s, w, c| s.execute(palette::Command::Duplicate, w, c));
    drawn("a step", cx);
    studio.update_in(cx, |s, w, c| s.change_zoom(Some(0.8), w, c));
    drawn("the zoom", cx);
    let position = studio.read_with(cx, |s, _| s.scroll.bounds().center());
    cx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-300.))),
        ..Default::default()
    });
    drawn("the wheel", cx);
    cx.simulate_resize(size(px(1100.), px(700.)));
    drawn("the window", cx);
}

#[gpui::test]
fn folding_hides_cards_and_unfolding_returns_them_without_a_workflow_edit(
    app: &mut TestAppContext,
) {
    let mut wire: serde_json::Value =
        serde_json::from_slice(include_bytes!("fixtures/order-check.lwflow")).unwrap();
    wire["layout"]["groups"] = json!([{"id": "prep", "name": "Prepare", "members": ["a", "b"]}]);
    let OpenedWorkflow::Editable(workflow) =
        decode_for_run(&wire.to_string().into_bytes()).unwrap()
    else {
        panic!("editable fixture");
    };
    let mut draft = Draft::new(workflow);
    draft.folded_blocks.clear();
    let (studio, cx) = mount_draft(app, draft);
    let revision = |s: &Studio, _: &App| s.document.editable().unwrap().document().revision();
    let original = studio.read_with(cx, revision);
    for (fold, card) in [
        (step_blocks::Fold::Step(Id::new("g").unwrap()), "node-y"),
        (step_blocks::Fold::Block(Id::new("prep").unwrap()), "node-a"),
    ] {
        let shown = |s: &Studio, _: &App| s.canvas_controls.borrow().contains_key(card);
        assert!(studio.read_with(cx, shown));
        for folded in [true, false] {
            studio.update_in(cx, |s, w, c| s.fold(&fold, folded, w, c));
            rest(cx);
            assert_eq!(studio.read_with(cx, shown), !folded);
            assert_eq!(studio.read_with(cx, revision), original);
        }
    }
}

#[gpui::test]
fn typing_and_cancelling_a_new_step_updates_the_ghost_without_a_workflow_edit(
    app: &mut TestAppContext,
) {
    let (studio, cx) = mount(app);
    choose(&studio, cx, "trim_0");
    rest(cx);
    let workflow = |s: &Studio, _: &App| s.document.editable().unwrap().workflow_bytes();
    let saved = studio.read_with(cx, workflow);
    assert!(studio.read_with(cx, |s, _| s.shows_step_form()));
    let entry = crate::catalog::registered_entry("text.trim", 1).unwrap();
    studio.update_in(cx, |s, w, c| {
        let target = s.document.editable().unwrap().target_after_selection();
        s.stage_entry(entry, target, w, c);
    });
    rest(cx);
    assert!(cx.debug_bounds("ghost-detail").is_some());
    let before = pictures(&studio, cx);
    cx.simulate_input("violet");
    rest(cx);
    assert!(pictures(&studio, cx) > before);
    assert_eq!(studio.read_with(cx, workflow), saved);

    cx.simulate_accessibility_activation();
    rest(cx);
    let spoken = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let spoken: serde_json::Value = serde_json::from_str(&spoken).unwrap();
    assert!(spoken["nodes"].as_object().unwrap().values().any(|node| {
        let aria = &node["aria"];
        aria["label"]
            .as_str()
            .is_some_and(|label| label.starts_with("New step"))
            && aria["description"]
                .as_str()
                .is_some_and(|words| words.contains("violet"))
    }));
    cx.simulate_keystrokes("escape");
    rest(cx);
    assert!(cx.debug_bounds("ghost-card").is_none());
    assert!(studio.read_with(cx, |s, _| s.shows_step_form()));
    assert_eq!(studio.read_with(cx, workflow), saved);
}

#[gpui::test]
fn a_run_repaints_progress_then_failure_and_replacing_the_draft_clears_it(
    app: &mut TestAppContext,
) {
    let draft = |to: &str| {
        let literal = |text: &str| {
            json!({
                "kind": "literal", "value": {"type": "Text", "value": text}
            })
        };
        let wire = json!({
            "schema_version": 1, "workflow_id": "replace", "name": "Replace",
            "revision": 1, "resources": [], "subflows": [], "layout": {"positions": {}},
            "variables": [{"id": "out", "name": "Out", "type": "Text", "scope": "output"}],
            "body": [{
                "id": "last", "kind": "action", "action": "text.replace", "version": 1,
                "inputs": {"text": literal("aaaa"), "from": literal("a"), "to": literal(to)},
                "outputs": {"text": "out"}
            }]
        });
        let OpenedWorkflow::Editable(workflow) =
            decode_for_run(wire.to_string().as_bytes()).unwrap()
        else {
            panic!("editable fixture");
        };
        Draft::new(workflow)
    };
    let (studio, cx) = mount_draft(app, draft(&"x".repeat(4096)));
    let ended = "flowchart-ended-last";
    let progress = "r4-run-node-mark-last";
    assert!(cx.debug_bounds(progress).is_none());
    assert!(cx.debug_bounds(ended).is_none());
    studio.update_in(cx, |s, w, c| s.run_and_hold(w, c));
    for _ in 0..16 {
        rest(cx);
        if cx.debug_bounds(progress).is_some() {
            break;
        }
    }
    assert!(cx.debug_bounds(progress).is_some());
    assert!(cx.debug_bounds(ended).is_none());
    studio.update(cx, |s, _| s.let_run_end());
    for _ in 0..16 {
        rest(cx);
        if cx.debug_bounds("run-results-status").is_some() {
            break;
        }
    }
    assert!(cx.debug_bounds("run-results-show-step").is_some());
    assert!(cx.debug_bounds(progress).is_none());
    assert!(cx.debug_bounds(ended).is_some());
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft("x"))), "", w, c);
        c.notify();
    });
    rest(cx);
    assert!(cx.debug_bounds("flowchart-title-last").is_some());
    assert!(cx.debug_bounds(ended).is_none());
}

#[gpui::test]
fn tab_goes_from_step_to_step_to_the_end_of_a_long_workflow(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let far = studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        assert_eq!(
            controls
                .values()
                .filter(|control| control.node.is_some())
                .count(),
            STEPS
        );
        let last = &controls[&format!("node-trim_{}", STEPS - 1)];
        let first = &controls["node-trim_0"];
        assert!(last.bounds.get().top() > px(2_000.));
        assert_eq!(last.bounds.get().size, first.bounds.get().size);
        last.focus.clone()
    });
    let first = studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()["node-trim_0"].focus.clone()
    });
    cx.update(|w, c| w.focus(&first, c));
    rest(cx);
    for at in 1..STEPS {
        for _ in 0..4 {
            cx.simulate_keystrokes("tab");
            rest(cx);
            if focused(&studio, cx).is_some_and(|key| key.starts_with("node-")) {
                break;
            }
        }
        assert_eq!(focused(&studio, cx), Some(format!("node-trim_{at}")));
    }
    assert!(cx.update(|w, _| far.is_focused(w)));
    // From far away the keyboard uses a step like any other.
    cx.update(|w, c| w.focus(&first, c));
    let up = |s: &mut Studio, _: &mut Window, c: &mut Context<Studio>| {
        s.scroll.set_offset(point(px(0.), px(-3_000.)));
        c.notify();
    };
    studio.update_in(cx, up);
    rest(cx);
    cx.simulate_keystrokes("enter");
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    rest(cx);
    let chosen = studio.read_with(cx, |s, _| s.document.editable().unwrap().selected.clone());
    assert_eq!(chosen.unwrap().as_str(), "trim_0");
}

#[gpui::test]
fn a_screen_reader_is_told_of_every_step(app: &mut TestAppContext) {
    let (_studio, cx) = mount(app);
    cx.simulate_accessibility_activation();
    rest(cx);
    cx.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
    let said = cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()));
    for at in 0..STEPS {
        assert!(said.contains(&format!("Trim {at}.")), "{at}");
    }
}
