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
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1366.), px(768.)));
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
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
    });
    rest(cx);
    (studio, cx)
}

/// Every frame that somebody asked for, and none that nobody did.
fn rest(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.run_until_parked();
        cx.update(|w, c| w.simulate_next_frame(c));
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
