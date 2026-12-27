//! Step by step and "Run up to" in a real window. The worker waits on its own
//! thread, so a look at the screen comes after a short real sleep.
use super::*;
use crate::studio::{Document, palette::Command as Cmd};
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_runtime::runtime_v1::Terminal;
use serde_json::{Value as Json, json};
use std::collections::HashSet;

fn said(kind: &str, value: Json) -> Json {
    json!({"kind":"literal","value":{"type":kind,"value":value}})
}

fn from(id: &str) -> Json {
    json!({"kind":"variable","id":id})
}

fn trim(id: &str, text: Json, to: &str) -> Json {
    json!({"id":id,"kind":"action","action":"text.trim","version":1,"label":format!("Trim {id}"),
        "inputs":{"text":text},"outputs":{"text":to}})
}

/// Trim, split, a loop over two parts with a trim, an If with one step in each
/// arm, and a last step that asks for an input.
fn wire() -> Vec<u8> {
    let variable = |id: &str, name: &str, kind: &str, scope: &str| json!({"id":id,"name":name,"type":kind,"scope":scope});
    let body = json!([
        trim("first", said("Text", json!(" a ")), "one"),
        {"id":"split","kind":"action","action":"text.split","version":1,
         "inputs":{"text":said("Text", json!("x ,y ")),"delimiter":said("Text", json!(","))},
         "outputs":{"parts":"parts"}},
        {"id":"every","kind":"for_each","items":"parts","item":"part",
         "body":[trim("each", from("part"), "two")]},
        {"id":"gate","kind":"if","version":2,"condition":said("Boolean", json!(true)),
         "then":[trim("yes", from("one"), "four")],"else":[trim("no", from("one"), "four")]},
        trim("last", from("asked"), "three")
    ]);
    let wire = json!({
        "schema_version": 1, "workflow_id": "steps", "name": "Steps", "revision": 0,
        "variables": [
            variable("asked", "Asked", "Text", "input"),
            variable("one", "One", "Text", "local"),
            variable("four", "Four", "Text", "local"),
            variable("parts", "Parts", "List", "local"),
            variable("part", "Part", "Text", "local"),
            variable("two", "Two", "Text", "output"),
            variable("three", "Three", "Text", "output"),
        ],
        "resources": [], "subflows": [], "layout": {"positions": {}}, "body": body
    });
    serde_json::to_vec(&wire).unwrap()
}

/// The same without the step that asks.
fn quiet() -> Vec<u8> {
    let mut wire: Json = serde_json::from_slice(&wire()).unwrap();
    wire["body"].as_array_mut().unwrap().pop();
    serde_json::to_vec(&wire).unwrap()
}

fn with_tail() -> Json {
    let mut wire: Json = serde_json::from_slice(&quiet()).unwrap();
    wire["body"]
        .as_array_mut()
        .unwrap()
        .extend((0..20).map(|at| trim(&format!("tail-{at}"), from("one"), "four")));
    wire
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }
}

fn mount(
    app: &mut TestAppContext,
    (wide, high): (f32, f32),
    wire: Vec<u8>,
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(Studio::new);
    cx.simulate_resize(size(px(wide), px(high)));
    cx.simulate_accessibility_activation();
    let flow = match decode(&wire).unwrap() {
        OpenedWorkflow::Editable(flow) => flow,
        OpenedWorkflow::ReadOnly(flow) => panic!("{:?}", flow.reason()),
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
    });
    settle(cx);
    (studio, cx)
}

/// A press of a key: down and up.
fn press(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_keystrokes(key);
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).expect(selector).center();
    cx.simulate_click(at, Default::default());
    settle(cx);
}

fn scroll_to_end(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, _| {
        let end = s.scroll.max_offset();
        s.scroll.set_offset(point(-end.x, -end.y));
        w.refresh();
    });
    settle(cx);
}

fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|w, _| w.debug_a11y_tree_json().unwrap().contains(text))
}

fn until(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    what: &str,
    met: impl Fn(&Studio) -> bool,
) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if studio.read_with(cx, |s, _| met(s)) {
            settle(cx);
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
        settle(cx);
    }
    let (at, left, passed) = studio.read_with(cx, |s, _| {
        let stepping = active(s).and_then(|active| active.stepping.as_ref());
        stepping.map_or((0, false, 0), |stepping| {
            let passed = stepping.gate.with(|shared| shared.passed);
            (stops(s), stepping.left.is_some(), passed)
        })
    });
    let active = cx.update(|w, _| w.is_window_active());
    panic!("{what} did not come: stop {at}, left {left}, passed {passed}, window {active}");
}

fn active(s: &Studio) -> Option<&Active> {
    s.in_memory.as_ref()?.active.as_ref()
}

fn waits(s: &Studio) -> Option<&str> {
    Some(active(s)?.waits_before()?.as_str())
}

fn waits_for(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &'static str) {
    until(studio, cx, step, |s| waits(s) == Some(step));
}

fn stops(s: &Studio) -> usize {
    let stepping = active(s).and_then(|active| active.stepping.as_ref());
    stepping
        .and_then(|stepping| stepping.stop.as_ref())
        .map_or(0, |stop| stop.number)
}

fn ends(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Terminal {
    until(studio, cx, "the end", |s| s.in_memory.is_none());
    studio.read_with(cx, |s, _| s.last_report().expect("a report").terminal)
}

/// The values that the last step gave: name, value, and what was there before.
fn fresh(s: &Studio) -> Vec<(String, String, Option<String>)> {
    let stepping = active(s).unwrap().stepping.as_ref().unwrap();
    let new = stepping.rows.iter().filter_map(|row| {
        let old = row.new.as_ref()?;
        let old = old.as_ref().map(|old| old.line(Locale::En));
        Some((row.name.clone(), row.seen.line(Locale::En), old))
    });
    new.collect()
}

fn choose(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str) {
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new(step).unwrap());
        c.notify();
    });
    settle(cx);
}

fn ran(s: &Studio) -> Vec<String> {
    let mut nodes: Vec<String> = Vec::new();
    for event in &s.last_report().unwrap().events {
        let node = event.node.as_str().to_owned();
        if !nodes.contains(&node) {
            nodes.push(node);
        }
    }
    nodes
}

#[std::prelude::v1::test]
fn list_preview_distinguishes_whitespace_literals_and_controls() {
    let items = vec![
        " x x\r\n\t ".to_owned(),
        r#"\n\u{a}""#.to_owned(),
        "·↵␍⇥…\0\u{202e}\u{2028}\u{206a}".to_owned(),
        String::new(),
    ];
    let preview = list_preview(&items, LIST_LETTERS);
    assert_eq!(
        preview,
        r#"["·x x␍↵⇥·", "\\n\\u{a}\"", "\u{b7}\u{21b5}\u{240d}\u{21e5}\u{2026}\u{0}\u{202e}\u{2028}\u{206a}", ""]"#
    );
    assert!(!preview.chars().any(crate::value_preview::unsafe_format));
    assert_eq!(list_preview(&[], LINE_LETTERS), "[]");
    assert_eq!(list_preview(&["  ".to_owned()], LINE_LETTERS), r#"["··"]"#);
}

#[std::prelude::v1::test]
fn list_preview_bounds_many_items_and_long_multibyte_text() {
    for limit in [LINE_LETTERS, LIST_LETTERS] {
        let long = ["ắ".repeat(limit * 2)];
        assert_eq!(
            list_preview(&long, limit),
            format!("[\"{}…", "ắ".repeat(limit - 2))
        );
        let many = vec![String::new(); limit * 2];
        let shown = list_preview(&many, limit);
        assert!(shown.starts_with(r#"["", """#));
        assert!(shown.ends_with('…'));
        assert!(shown.chars().count() <= limit + 1);
        let long_escape = [format!("{}\\", "a".repeat(limit - 3))];
        assert_eq!(
            list_preview(&long_escape, limit),
            format!("[\"{}…", "a".repeat(limit - 3))
        );
    }
}

#[gpui::test]
fn stepping_list_preview_is_compact_and_keeps_the_result_bytes(app: &mut TestAppContext) {
    let mut wire: Json = serde_json::from_slice(&quiet()).unwrap();
    wire["variables"][3]["scope"] = json!("output");
    let input = "x\n,y\t,\\n,";
    wire["body"][1]["inputs"]["text"] = said("Text", json!(input));
    let (studio, cx) = mount(app, (520., 430.), serde_json::to_vec(&wire).unwrap());
    for step in ["first", "split", "every"] {
        press(cx, "f10");
        waits_for(&studio, cx, step);
    }
    let expected = r#"["x↵", "y⇥", "\\n", ""]"#;
    assert_eq!(
        studio.read_with(cx, |s, _| fresh(s)),
        vec![("Parts".to_owned(), expected.to_owned(), None)]
    );
    let label = serde_json::to_string(&format!("Parts. {expected}. New")).unwrap();
    assert!(says(cx, &label));
    click(cx, "run-go-on");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
    studio.read_with(cx, |s, _| {
        let outputs = &s.last_report().unwrap().outputs;
        assert!(outputs.iter().any(|(id, value)| {
            id.as_str() == "parts"
                && matches!(value, Value::ListText(items) if items == &["x\n", "y\t", "\\n", ""])
        }));
    });
}

#[gpui::test]
fn stepping_from_right_dock_results_reveals_the_node_and_returns(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    press(cx, "f10");
    waits_for(&studio, cx, "first");
    click(cx, "run-go-on");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
    cx.executor().advance_clock(Duration::from_secs(3));
    settle(cx);
    let dock = cx.debug_bounds("right-panel-content").unwrap();
    assert!(cx.debug_bounds("results-sheet").is_some());
    assert!(cx.debug_bounds("designer-scroll").unwrap().right() <= dock.left());
    for step in ["first", "split"] {
        press(cx, "f10");
        waits_for(&studio, cx, step);
        studio.update_in(cx, |s, w, _| {
            let controls = s.canvas_controls.borrow();
            let node = &controls[&format!("node-{step}")];
            assert!(node.drawn && node.focus.is_rendered(w));
            assert!(node.bounds.get().intersects(&s.clear_view()));
            assert!(s.running_mark(&Id::new(step).unwrap()) == Some(RunningMark::Next));
        });
    }
    press(cx, "shift-f5");
    assert_eq!(ends(&studio, cx), Terminal::Stopped);
    assert!(cx.debug_bounds("results-sheet").is_some());
    assert!(cx.debug_bounds("designer-scroll").unwrap().right() <= dock.left());
    click(cx, "toggle-properties");
    assert!(cx.debug_bounds("results-sheet").is_none());
    assert!(cx.debug_bounds("right-panel-content").is_none());
    assert!(cx.debug_bounds("designer-camera-strip").is_some());
}

#[gpui::test]
fn stepping_into_a_folded_loop_reveals_the_paused_card(app: &mut TestAppContext) {
    // Leave enough canvas after the loop to scroll it out of sight.
    let (studio, cx) = mount(
        app,
        (1440., 900.),
        serde_json::to_vec(&with_tail()).unwrap(),
    );
    let loop_id = Id::new("every").unwrap();
    studio.update(cx, |s, c| {
        s.document
            .editable_mut()
            .unwrap()
            .folded
            .insert(loop_id.clone());
        c.notify();
    });
    settle(cx);
    for step in ["first", "split", "every"] {
        press(cx, "f10");
        waits_for(&studio, cx, step);
    }

    scroll_to_end(&studio, cx);
    studio.read_with(cx, |s, _| {
        let card = s.canvas_controls.borrow()["node-every"].bounds.get();
        assert!(!card.intersects(&s.clear_view()), "{card:?}");
    });

    press(cx, "f10");
    waits_for(&studio, cx, "each");
    let paused = cx
        .debug_bounds("flowchart-next-every")
        .expect("paused loop");
    studio.update_in(cx, |s, w, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.folded.contains(&loop_id));
        let controls = s.canvas_controls.borrow();
        assert!(
            !controls
                .get("node-each")
                .is_some_and(|card| card.drawn && card.focus.is_rendered(w))
        );
        let clear = s.clear_view();
        assert!(clear.contains(&paused.center()), "{paused:?} {clear:?}");
    });
    press(cx, "shift-f5");
    assert_eq!(ends(&studio, cx), Terminal::Stopped);
}

#[gpui::test]
fn stepping_in_steps_reveals_the_child_of_a_folded_loop(app: &mut TestAppContext) {
    let mut wire: Json = serde_json::from_slice(&quiet()).unwrap();
    // The untaken arm puts the next executable row far below the loop header
    // and makes Steps use indexed row layout.
    let body = wire["body"].as_array_mut().unwrap();
    let mut gate = body.pop().unwrap();
    gate["condition"] = said("Boolean", json!(false));
    gate["then"] = Json::Array(
        (0..48)
            .map(|at| trim(&format!("skipped-{at}"), from("part"), "two"))
            .collect(),
    );
    gate["else"] = body[2]["body"].take();
    body[2]["body"] = json!([gate]);

    let (studio, cx) = mount(app, (1440., 520.), serde_json::to_vec(&wire).unwrap());
    let loop_id = Id::new("every").unwrap();
    let selected = Id::new("first").unwrap();
    let also_selected = Id::new("split").unwrap();
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.select_view(View::Steps);
        draft.folded.insert(loop_id.clone());
        draft.selected = Some(selected.clone());
        draft.additional_steps.insert(also_selected.clone());
        c.notify();
    });
    settle(cx);
    assert!(cx.debug_bounds("steps-row-node-each").is_none());
    for step in ["first", "split", "every", "gate"] {
        press(cx, "f10");
        waits_for(&studio, cx, step);
    }
    let child = cx.debug_bounds("steps-row-node-each").expect("open row");
    assert!(studio.read_with(cx, |s, _| child.top() >= s.scroll.bounds().bottom()));

    press(cx, "f10");
    waits_for(&studio, cx, "each");
    let child = cx.debug_bounds("steps-row-node-each").expect("paused row");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref(), Some(&selected));
        assert_eq!(draft.additional_steps, HashSet::from([also_selected]));
        assert_eq!(draft.folded, HashSet::from([loop_id]));
        let viewport = s.scroll.bounds();
        assert!(viewport.contains(&child.center()), "{child:?} {viewport:?}");
    });
    press(cx, "shift-f5");
    assert_eq!(ends(&studio, cx), Terminal::Stopped);
}

#[gpui::test]
fn stepping_inside_the_first_if_of_a_folded_block_reveals_its_card(app: &mut TestAppContext) {
    let mut wire = with_tail();
    wire["layout"]["groups"] = json!([{
        "id": "checks", "name": "Checks", "members": ["gate", "tail-0"]
    }]);
    let (studio, cx) = mount(app, (1440., 900.), serde_json::to_vec(&wire).unwrap());
    let block = Id::new("checks").unwrap();
    let selected = Id::new("first").unwrap();
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        assert_eq!(draft.folded_blocks, HashSet::from([block.clone()]));
        draft.selected = Some(selected.clone());
        c.notify();
    });
    settle(cx);
    for step in ["first", "split", "every", "each", "each", "gate"] {
        press(cx, "f10");
        waits_for(&studio, cx, step);
    }

    scroll_to_end(&studio, cx);
    studio.read_with(cx, |s, _| {
        let card = s.canvas_controls.borrow()["node-gate"].bounds.get();
        assert!(!card.intersects(&s.clear_view()), "{card:?}");
    });

    press(cx, "f10");
    waits_for(&studio, cx, "yes");
    let paused = cx
        .debug_bounds("flowchart-next-gate")
        .expect("paused block card");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref(), Some(&selected));
        assert!(draft.additional_steps.is_empty());
        assert!(draft.folded.is_empty());
        assert_eq!(draft.folded_blocks, HashSet::from([block]));
        let clear = s.clear_view();
        assert!(clear.contains(&paused.center()), "{paused:?} {clear:?}");
    });
    press(cx, "shift-f5");
    assert_eq!(ends(&studio, cx), Terminal::Stopped);
}

#[gpui::test]
fn first_step_hint_is_only_shown_while_held(app: &mut TestAppContext) {
    let mut wire: Json = serde_json::from_slice(&quiet()).unwrap();
    wire["body"] = json!([{
        "id":"wait","kind":"action","action":"system.wait","version":2,"label":"Wait first",
        "inputs":{"duration":said("Duration", json!(5_000))},"outputs":{}
    }]);
    let (studio, cx) = mount(app, (1440., 900.), serde_json::to_vec(&wire).unwrap());
    let hint = "Press Next step to run Wait first. Its result will show here.";
    press(cx, "f10");
    waits_for(&studio, cx, "wait");
    assert!(says(cx, hint));

    press(cx, "f10");
    assert!(says(cx, "Running Wait first. Step 1"));
    assert!(!says(cx, hint));
    press(cx, "shift-f5");
    assert_eq!(ends(&studio, cx), Terminal::Stopped);
}

#[gpui::test]
fn every_press_goes_one_step_and_shows_what_it_gave(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    let bytes = |s: &Studio, _: &App| s.document.editable().unwrap().workflow_bytes();
    let before = studio.read_with(cx, bytes);
    press(cx, "f10");
    waits_for(&studio, cx, "first");
    assert!(says(cx, "Waiting before Trim first. Step 1"));
    assert!(says(cx, "Inputs: Typed text"));
    assert!(cx.debug_bounds("library-add-text.trim").is_none());
    assert!(says(cx, "Paused"));
    assert!(studio.read_with(cx, |s, _| s.toolbar_run_time()).is_none());
    assert!(cx.debug_bounds("toolbar-paused").is_some());
    assert!(says(
        cx,
        "Press Next step to run Trim first. Its result will show here."
    ));
    studio.update_in(cx, |s, w, _| {
        let stepping = active(s).unwrap().stepping.as_ref().unwrap();
        assert!(stepping.next.is_focused(w), "Enter goes on");
        assert!(fresh(s).is_empty());
        let mark = s.running_mark(&Id::new("first").unwrap());
        assert!(mark == Some(RunningMark::Next));
    });
    // Nothing moves by itself.
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(2));
        settle(cx);
    }
    assert_eq!(studio.read_with(cx, |s, _| stops(s)), 1);

    press(cx, "f10");
    waits_for(&studio, cx, "split");
    assert!(says(cx, "Paused"));
    assert!(cx.debug_bounds("toolbar-paused").is_some());
    let gave = |name: &str, now: &str, old: Option<&str>| {
        vec![(name.to_owned(), now.to_owned(), old.map(str::to_owned))]
    };
    assert_eq!(
        studio.read_with(cx, |s, _| fresh(s)),
        gave("One", "a", None)
    );
    assert!(says(cx, "One. a. New"));
    // The line has all of a short value.
    assert!(cx.debug_bounds("run-step-text").is_none());
    press(cx, "enter");
    waits_for(&studio, cx, "every");
    assert_eq!(studio.read_with(cx, |s, _| fresh(s).len()), 1);
    click(cx, "run-next-step");
    waits_for(&studio, cx, "each");
    // Each round waits before each of its steps.
    assert!(says(cx, "item 1 of 2"));
    press(cx, "f10");
    until(&studio, cx, "the second round", |s| stops(s) == 5);
    assert_eq!(
        studio.read_with(cx, |s, _| waits(s).map(str::to_owned)),
        Some("each".into())
    );
    assert!(says(cx, "item 2 of 2"));
    assert!(cx.debug_bounds("flowchart-next-each").is_some());
    cx.simulate_resize(size(px(520.), px(430.)));
    settle(cx);
    let visible = |cx: &mut VisualTestContext, id: &'static str| {
        let card = cx.debug_bounds(id).unwrap();
        let clear = studio.read_with(cx, |s, _| s.clear_view());
        assert!(clear.contains(&card.center()), "{id} {card:?} {clear:?}");
    };
    visible(cx, "flowchart-next-each");
    let now = studio.read_with(cx, |s, _| fresh(s));
    assert!(now.contains(&("Two".into(), "x".into(), None)), "{now:?}");
    press(cx, "f10");
    waits_for(&studio, cx, "gate");
    let now = studio.read_with(cx, |s, _| fresh(s));
    assert!(
        now.contains(&("Two".into(), "y".into(), Some("x".into()))),
        "{now:?}"
    );
    press(cx, "f10");
    waits_for(&studio, cx, "yes");
    visible(cx, "flowchart-next-yes");
    press(cx, "f10");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
    assert_eq!(studio.read_with(cx, bytes), before);
    let ran = studio.read_with(cx, |s, _| ran(s));
    assert_eq!(ran, ["first", "split", "every", "each", "gate", "yes"]);
}

#[gpui::test]
fn a_held_key_goes_one_step_only(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    let key = gpui::Keystroke::parse("f10").unwrap();
    let hold = |cx: &mut VisualTestContext| {
        for _ in 0..30 {
            cx.simulate_keystrokes("f10");
            std::thread::sleep(Duration::from_millis(1));
            settle(cx);
        }
    };
    hold(cx);
    waits_for(&studio, cx, "first");
    hold(cx);
    assert_eq!(studio.read_with(cx, |s, _| stops(s)), 1);
    cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    hold(cx);
    waits_for(&studio, cx, "split");
}

#[gpui::test]
fn go_on_runs_the_rest_and_stop_ends_at_a_stop(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    press(cx, "f10");
    waits_for(&studio, cx, "first");
    press(cx, "f10");
    waits_for(&studio, cx, "split");
    click(cx, "run-go-on");
    assert!(cx.debug_bounds("run-next-step").is_none());
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);

    cx.executor().advance_clock(Duration::from_secs(3));
    settle(cx);
    press(cx, "f10");
    waits_for(&studio, cx, "first");
    press(cx, "shift-f5");
    assert_eq!(ends(&studio, cx), Terminal::Stopped);
    assert!(studio.read_with(cx, |s, _| ran(s)).is_empty());
}

#[gpui::test]
fn a_run_up_to_a_step_runs_and_asks_for_no_more(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), wire());
    let again = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_secs(3));
        settle(cx);
    };
    // Without a step it says what is missing.
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().selected = None
    });
    press(cx, "ctrl-f10");
    studio.read_with(cx, |s, _| {
        assert!(s.in_memory.is_none() && s.results.is_none());
    });

    choose(&studio, cx, "split");
    press(cx, "ctrl-f10");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
    assert_eq!(studio.read_with(cx, |s, _| ran(s)), ["first", "split"]);
    assert!(says(cx, "Only up to"));

    again(cx);
    choose(&studio, cx, "each");
    press(cx, "ctrl-f10");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
    assert!(says(cx, "Only up to Trim each, in the first of 2 rounds"));

    again(cx);
    choose(&studio, cx, "no");
    press(cx, "ctrl-f10");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
    assert!(says(cx, "Trim no was not reached"));

    // The last step reads what the user has to give.
    again(cx);
    choose(&studio, cx, "last");
    press(cx, "ctrl-f10");
    studio.read_with(cx, |s, _| {
        let panel = s.in_memory.as_ref().expect("the questions");
        assert_eq!((panel.inputs.len(), panel.active.is_none()), (1, true));
    });
}

#[gpui::test]
fn the_arrow_beside_run_offers_the_other_ways(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().selected = None
    });
    let whole = |cx: &mut VisualTestContext| {
        let run = cx.debug_bounds("runtime-v1-run").unwrap();
        run.union(&cx.debug_bounds("run-menu-trigger").unwrap())
    };
    let slot = whole(cx);
    assert_eq!(f32::from(slot.size.width), EXECUTION_SLOT_WIDTH);
    click(cx, "run-menu-trigger");
    assert!(cx.debug_bounds("run-menu").is_some());
    studio.read_with(cx, |s, _| {
        assert!(s.reason(Cmd::RunUpTo).is_some());
        assert!(s.reason(Cmd::StepByStep).is_none() && s.reason(Cmd::RunAll).is_none());
    });
    assert!(says(cx, "Choose one step first."));
    // The one that cannot be chosen does nothing.
    click(cx, "run.up_to");
    assert!(studio.read_with(cx, |s, _| s.in_memory.is_none()));
    press(cx, "escape");
    assert!(cx.debug_bounds("run-menu").is_none());
    studio.update_in(cx, |s, w, _| assert!(s.run_menu_trigger.is_focused(w)));

    choose(&studio, cx, "split");
    press(cx, "enter");
    assert!(cx.debug_bounds("run-menu").is_some());
    assert!(says(cx, "Run up to "));
    for _ in 0..2 {
        press(cx, "down");
    }
    press(cx, "enter");
    waits_for(&studio, cx, "first");
    // Stop has the place of both.
    assert_eq!(cx.debug_bounds("runtime-v1-toolbar-stop"), Some(slot));
    assert!(cx.debug_bounds("run-menu-trigger").is_none());
    press(cx, "shift-f5");
    ends(&studio, cx);
}

#[gpui::test]
fn the_buttons_are_in_sight_in_every_window(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1920., 1080.), quiet());
    press(cx, "f10");
    waits_for(&studio, cx, "first");
    press(cx, "f10");
    waits_for(&studio, cx, "split");
    for (wide, high) in [
        (1920., 1080.),
        (1280., 760.),
        (1024., 700.),
        (800., 600.),
        (640., 480.),
        (520., 430.),
    ] {
        cx.simulate_resize(size(px(wide), px(high)));
        settle(cx);
        for button in ["toolbar-paused", "run-next-step", "run-go-on"] {
            let at = cx
                .debug_bounds(button)
                .unwrap_or_else(|| panic!("{button} {wide}"));
            assert!(
                at.left() >= px(0.) && at.right() <= px(wide),
                "{button} {wide}: {at:?}"
            );
            assert!(
                at.top() >= px(0.) && at.bottom() <= px(high),
                "{button} {high}: {at:?}"
            );
        }
    }
    click(cx, "run-next-step");
    waits_for(&studio, cx, "every");
}

#[std::prelude::v1::test]
fn a_screen_reader_never_gets_the_name_of_a_file() {
    let file = Seen::Text {
        icon: Icon::File,
        text: "salaries.csv".into(),
        list_line: None,
        path: true,
    };
    assert_eq!(file.said(Locale::En), "");
    assert_eq!(file.line(Locale::En), "salaries.csv");
}
