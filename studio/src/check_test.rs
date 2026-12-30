use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value as Wire, json};
use std::time::Duration;

fn text(value: &str) -> Wire {
    json!({"kind":"literal","value":{"type":"Text","value":value}})
}

fn replace(id: &str, find: &str) -> Wire {
    json!({"id":id,"kind":"action","action":"text.replace","version":1,
        "inputs":{"text":text("a/b"),"from":text(find),"to":text("-")},
        "outputs":{"text":"out"}})
}

fn log(id: &str) -> Wire {
    json!({"id":id,"kind":"action","action":"system.log","version":1,
        "inputs":{"message":text("a")},"outputs":{}})
}

fn read() -> Wire {
    json!({"id":"read","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"orders.csv"}}},
        "outputs":{"table":"table"}})
}

fn wire(body: Wire) -> Vec<u8> {
    let wire = json!({
        "schema_version": 1, "workflow_id": "orders", "name": "Orders", "revision": 0,
        "variables": [
            {"id":"contract","name":"With a contract","type":"Boolean","scope":"input"},
            {"id":"out","name":"Clean","type":"Text","scope":"output"},
            {"id":"held","name":"Held","type":"Text","scope":"local"},
            {"id":"orders","name":"Orders","type":"DataTable","scope":"input"},
            {"id":"table","name":"Rows","type":"DataTable","scope":"local"}
        ],
        "resources": [], "subflows": [], "layout": {"positions": {}}, "body": body
    });
    serde_json::to_vec(&wire).unwrap()
}

fn draft(body: Wire) -> Draft {
    let flow = match decode(&wire(body)).unwrap() {
        OpenedWorkflow::Editable(flow) => flow,
        OpenedWorkflow::ReadOnly(one) => panic!("{:?}", one.reason()),
    };
    Draft::new(flow)
}

/// What the list says about these steps, in its order.
fn told(body: Wire) -> Vec<(Option<String>, bool, String)> {
    let found = look(&draft(body), &[]);
    let one = |one: &Finding| {
        let step = one.step.as_ref().map(|id| id.as_str().to_owned());
        (step, one.stops(), one.title(Locale::En))
    };
    found.iter().map(one).collect()
}

fn mount(app: &mut TestAppContext, body: Wire) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft(body))), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
    });
    settle(cx);
    (studio, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_click(at.center(), Modifiers::default());
    settle(cx);
}

/// A key as a hand presses it: down, some repeats, then up.
fn press(cx: &mut VisualTestContext, key: &'static str, repeats: usize) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    for at in 0..=repeats {
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: at > 0,
            prefer_character_input: false,
        });
        settle(cx);
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
}

fn selected(s: &Studio, _: &App) -> Option<String> {
    let step = s.document.editable()?.selected.as_ref()?;
    Some(step.as_str().to_owned())
}

/// The bytes and the history: looking changes neither.
fn work(s: &Studio, _: &App) -> (Vec<u8>, lensweft_editor::HistoryStateId) {
    let draft = s.document.editable().unwrap();
    (draft.workflow_bytes(), draft.editor().history_state())
}

fn sees(cx: &mut VisualTestContext, words: &str) -> bool {
    cx.update(|w, _| w.debug_a11y_tree_json().unwrap().contains(words))
}

#[test]
fn what_stops_a_run_comes_first_and_the_rest_in_the_order_of_the_steps() {
    let empty_if = json!({"id":"if","kind":"if","version":2,
        "condition":{"kind":"variable","id":"contract"},"then":[],"else":[]});
    let nested = json!({"id":"outer","kind":"if","version":2,
        "condition":{"kind":"variable","id":"contract"},"then":[replace("in", "")],"else":[]});
    let trim = json!({"id":"trim","kind":"action","action":"text.trim","version":1,
        "inputs":{"text":text("")},"outputs":{"text":"held"}});
    let some = |step: &str, stops, words: &str| (Some(step.to_owned()), stops, words.to_owned());
    assert_eq!(
        told(json!([empty_if, replace("fine", "/"), nested, trim])),
        [
            some("in", true, "The text to find is empty"),
            some("if", false, "This If has no steps"),
            some("trim", false, "The text is empty"),
        ]
    );
    assert_eq!(told(json!([replace("fine", "/")])), []);
    assert_eq!(told(json!([])), []);
}

#[test]
fn a_control_leaf_is_never_an_empty_if() {
    let choice = json!({"id":"choice","kind":"if","version":2,
        "condition":{"kind":"variable","id":"contract"},
        "then":[{"kind":"break","version":1,"id":"leave"}],
        "else":[{"kind":"continue","version":1,"id":"skip"}]});
    let rows = json!({"id":"rows","kind":"for_each",
        "items":"orders","item":"held","body":[choice]});
    let empty = json!({"id":"empty","kind":"if","version":2,
        "condition":{"kind":"variable","id":"contract"},"then":[],"else":[]});
    let stop = json!({"kind":"stop","version":1,"id":"finish"});
    let mut found = Vec::new();
    known(&draft(json!([rows, empty, stop])), &mut found);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].step.as_ref().unwrap().as_str(), "empty");
    assert_eq!(found[0].what, What::EmptyIf);
    assert!(!found[0].stops());
}

#[test]
fn a_text_may_have_exactly_as_many_bytes_as_a_step_takes() {
    let of = |bytes: usize| {
        let step = json!({"id":"trim","kind":"action","action":"text.trim","version":1,
            "inputs":{"text":text(&"é".repeat(bytes / 2))},"outputs":{"text":"held"}});
        look(&draft(json!([step])), &[])
    };
    assert_eq!(of(MAX_TEXT_BYTES), []);
    let found = of(MAX_TEXT_BYTES + 2);
    assert_eq!(found.len(), 1);
    assert!(found[0].holds() && found[0].field == Some("text"));
    let reason = found[0].reason(Locale::En).unwrap();
    assert_eq!(reason, "It has 8,194 bytes. A step takes at most 8,192.");
    // Set variable has an input and an output of one name. Only the input is
    // too long.
    let set = json!({"id":"set","kind":"action","action":"var.set","version":1,
        "inputs":{"value":text(&"é".repeat(MAX_TEXT_BYTES / 2 + 1))},
        "outputs":{"value":"held"}});
    let found = look(&draft(json!([set])), &[]);
    assert!(found.len() == 1 && found[0].holds() && found[0].field == Some("value"));
}

/// The list asks the run itself, so it says what the run would say.
#[test]
fn a_step_that_a_run_refuses_is_named_with_what_to_do() {
    let ask = json!({"id":"ask","kind":"action","action":"system.wait","version":2,
        "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":86400000}}},
        "outputs":{}});
    let mut again = ask.clone();
    again["id"] = "again".into();
    let found = look(&draft(json!([ask, again])), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].stops() && !found[0].holds());
    assert_eq!(found[0].title(Locale::En), "The waits are too long");
    assert!(found[0].reason(Locale::Vi).unwrap().contains("24 giờ"));
}

/// What a run cannot ask for hides nothing: the step that reads it is named.
#[test]
fn a_table_that_a_run_cannot_ask_for_is_named_at_the_step_that_reads_it() {
    let rows = json!({"id":"rows","kind":"for_each",
        "items":"orders","item":"held","body":[]});
    let found = look(&draft(json!([rows, replace("later", "")])), &[]);
    let titles: Vec<_> = found.iter().map(|one| one.title(Locale::En)).collect();
    assert_eq!(
        titles,
        [
            "A run cannot ask for Orders",
            "The text to find is empty",
            "This loop has no steps"
        ]
    );
    assert_eq!(found[0].step.as_ref().unwrap().as_str(), "rows");
}

#[test]
fn a_long_text_is_named_in_every_step_and_the_number_counts_all() {
    let name = json!({"id":"name","kind":"action","action":"text.sanitize_filename","version":1,
        "inputs":{"text":text(&"a".repeat(MAX_TEXT_BYTES + 1))},"outputs":{"name":"held"}});
    let found = look(&draft(json!([name])), &[]);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].holds() && found[0].field == Some("text"),
        "{found:?}"
    );
    let blank = |at| {
        json!({"id":format!("t{at}"),"kind":"action","action":"text.trim","version":1,
            "inputs":{"text":text("")},"outputs":{"text":"held"}})
    };
    let mut body: Vec<_> = (0..LIMIT + 6).map(blank).collect();
    body.push(replace("last", ""));
    let found = look(&draft(json!(body)), &[]);
    assert!(
        found.len() == LIMIT + 7 && found[0].holds(),
        "{}",
        found.len()
    );
}

#[gpui::test]
fn every_kind_of_step_opens_where_it_has_to_change(app: &mut TestAppContext) {
    let set = json!({"id":"set","kind":"action","action":"var.set","version":1,
        "inputs":{"value":text(&"a".repeat(MAX_TEXT_BYTES + 1))},"outputs":{"value":"held"}});
    let empty_if = json!({"id":"if","kind":"if","version":2,
        "condition":{"kind":"variable","id":"contract"},"then":[],"else":[]});
    let (studio, cx) = mount(app, json!([set, empty_if]));
    // The long text is not read out with the list.
    keys(cx, "f5");
    assert!(!sees(cx, &"a".repeat(2_000)));
    let before = studio.read_with(cx, work);
    // Held down, the key does nothing until it goes up, and then once.
    press(cx, "enter", 4);
    cx.update(|w, c| assert!(studio.read(c).file_focus[1].is_focused(w), "the value"));
    keys(cx, "f5 tab");
    press(cx, "space", 0);
    assert_eq!(studio.read_with(cx, selected).as_deref(), Some("if"));
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(
            s.focus.is_focused(w) && !s.check_open(),
            "the step on the canvas"
        );
        assert!(s.show_panel(Panel::Properties, w));
    });
    assert_eq!(studio.read_with(cx, work), before);
}

#[gpui::test]
fn opening_a_set_value_finding_replaces_data_or_results_with_properties(app: &mut TestAppContext) {
    for (tab, extent) in [
        ("lower-data", (1440., 900.)),
        ("lower-results", (640., 480.)),
    ] {
        let set = json!({"id":"set","kind":"action","action":"var.set","version":1,
            "inputs":{"value":text(&"a".repeat(MAX_TEXT_BYTES + 1))},"outputs":{"value":"held"}});
        let (studio, cx) = mount(app, json!([set]));
        cx.simulate_resize(size(px(extent.0), px(extent.1)));
        settle(cx);
        if cx.debug_bounds("right-panel-tabs").is_none() {
            click(cx, "toggle-properties");
        }
        click(cx, tab);
        assert!(studio.read_with(cx, |s, _| s.lower_tab().is_some()));
        let before = studio.read_with(cx, work);
        keys(cx, "f5");
        assert!(studio.read_with(cx, |s, _| s.check_open()));
        click(cx, "check-open-0");
        assert_eq!(studio.read_with(cx, selected).as_deref(), Some("set"));
        assert_eq!(studio.read_with(cx, work), before);
        assert!(cx.debug_bounds("designer-scroll").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            let field = &s.file_focus[1];
            assert!(s.lower_tab().is_none() && !s.check_open());
            assert!(field.is_rendered(w) && field.is_focused(w));
        });
    }
}

#[gpui::test]
fn the_list_goes_with_its_panel_and_keeps_the_keyboard(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([replace("one", ""), replace("two", "/")]));
    keys(cx, "f5 ctrl-alt-f");
    studio.read_with(cx, |s, _| assert!(s.workbench.focus && !s.check_open()));
    keys(cx, "escape");
    studio.read_with(cx, |s, _| assert!(!s.workbench.focus));
    // The last entry goes away while its button has the keyboard.
    let id = |id: &str| Id::new(id).unwrap();
    studio.update_in(cx, |s, w, c| {
        let mut other = draft(json!([replace("one", ""), replace("two", "")]));
        other.selected = Some(id("one"));
        s.replace_document(Document::Editable(Box::new(other)), "", w, c);
        w.focus(&s.focus, c);
    });
    keys(cx, "f5 tab");
    cx.update(|w, c| assert!(studio.read(c).check.open[1].is_focused(w)));
    studio.update_in(cx, |s, w, c| {
        s.check.found.truncate(1);
        s.check.pin = None;
        let mut other = draft(json!([replace("one", "")]));
        other.selected = Some(id("one"));
        s.document = Document::Editable(Box::new(other));
        s.refresh_check(w, c);
    });
    cx.update(|w, c| assert!(studio.read(c).check.open[0].is_focused(w)));
}

#[gpui::test]
fn the_list_leads_to_the_input_and_follows_the_repair(app: &mut TestAppContext) {
    let body = json!([
        replace("first", "/"),
        replace("second", ""),
        replace("third", "")
    ]);
    let (studio, cx) = mount(app, body);
    let before = studio.read_with(cx, work);
    // The number and the marks are there before anyone asks.
    assert!(cx.debug_bounds("check-count").is_some());
    assert!(cx.debug_bounds("r4-run-check-mark-second").is_some());
    assert!(cx.debug_bounds("r4-run-check-mark-first").is_none());
    keys(cx, "f5");
    assert!(cx.debug_bounds("check-finding-1").is_some());
    assert!(cx.debug_bounds("check-finding-2").is_none());
    assert!(sees(cx, "2 to fix before it can run"));
    // A press on the entry shows its step and keeps the list.
    click(cx, "check-finding-1");
    assert_eq!(studio.read_with(cx, selected).as_deref(), Some("third"));
    assert!(studio.read_with(cx, |s, _| s.check_open()));
    // The button opens the step at the input that has to change.
    click(cx, "check-open-0");
    assert_eq!(studio.read_with(cx, selected).as_deref(), Some("second"));
    assert!(studio.read_with(cx, |s, _| !s.check_open()));
    cx.update(|w, c| {
        assert!(
            studio.read(c).file_focus[1].is_focused(w),
            "Find has the keys"
        )
    });
    assert_eq!(studio.read_with(cx, work), before);

    keys(cx, "enter");
    cx.simulate_input("/");
    keys(cx, "enter");
    assert_ne!(studio.read_with(cx, work), before);
    assert!(cx.debug_bounds("r4-run-check-mark-second").is_none());
    assert!(cx.debug_bounds("r4-run-check-mark-third").is_some());
    keys(cx, "f5");
    assert!(sees(cx, "1 to fix before it can run"));
    keys(cx, "escape ctrl-z");
    assert_eq!(studio.read_with(cx, |s, _| s.check.stops()), 2);
}

/// The list stands in for Properties only: Data and Results stay one press away.
#[gpui::test]
fn the_tabs_stay_above_the_list(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([replace("one", ""), log("two")]));
    let tabs = ["right-properties-tab", "lower-data", "lower-results"];
    for (width, height) in [(1440., 900.), (1280., 720.)] {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let before = tabs.map(|tab| cx.debug_bounds(tab).expect(tab));
        assert!(cx.debug_bounds("open-tab-line").is_some());
        keys(cx, "f5");
        assert!(cx.debug_bounds("check-panel").is_some(), "{width}");
        let after = tabs.map(|tab| cx.debug_bounds(tab).expect(tab));
        assert_eq!(before[2].right(), after[2].right(), "{width}");
        // None of the three is open now.
        assert!(cx.debug_bounds("open-tab-line").is_none(), "{width}");
        let close = cx.debug_bounds("check-close").unwrap();
        assert!(after.iter().all(|tab| tab.bottom() <= close.top()));
        for (tab, open) in [
            ("lower-data", Some(lower_panel::Tab::Data)),
            ("lower-results", Some(lower_panel::Tab::Results)),
            ("right-properties-tab", None),
        ] {
            click(cx, tab);
            studio.read_with(cx, |s, _| {
                assert!(!s.check_open() && s.lower_tab() == open, "{tab} at {width}");
            });
            let line = cx.debug_bounds("open-tab-line").unwrap();
            let tab = cx.debug_bounds(tab).unwrap();
            // The same sign in the same place of each.
            assert_eq!(line.left() - tab.left(), px(8.), "{tab:?} {line:?}");
            assert_eq!(tab.right() - line.right(), px(8.));
            assert_eq!(tab.bottom() - line.bottom(), px(3.));
            keys(cx, "f5");
            assert!(studio.read_with(cx, |s, _| s.check_open()), "{width}");
        }
        click(cx, "check-close");
        assert!(cx.debug_bounds("open-tab-line").is_some());
    }
}

#[gpui::test]
fn run_opens_the_list_while_something_stops_it(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([replace("one", "")]));
    let runs = |s: &Studio, _: &App| s.in_memory_generation;
    let before = studio.read_with(cx, runs);
    for press in ["ctrl-f5", "click"] {
        match press {
            "click" => click(cx, "runtime-v1-run"),
            press => keys(cx, press),
        }
        studio.read_with(cx, |s, c| {
            assert!(s.check_open() && s.in_memory.is_none(), "{press}");
            assert_eq!(runs(s, c), before, "{press}");
        });
        cx.update(|w, c| assert!(studio.read(c).check.open[0].is_focused(w), "{press}"));
        // Escape gives the panel back, and the keyboard goes to the button.
        keys(cx, "escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(!s.check_open(), "{press}");
            assert!(s.test_trigger.is_focused(w), "{press}");
        });
    }
    // Repaired, the same key starts the run.
    keys(cx, "f5");
    click(cx, "check-open-0");
    keys(cx, "enter");
    cx.simulate_input("/");
    keys(cx, "enter ctrl-f5");
    let after = studio.read_with(cx, runs);
    assert!(after > before && !studio.read_with(cx, |s, _| s.check_open()));
}

#[gpui::test]
fn another_step_brings_its_properties_and_delete_changes_nothing(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([replace("one", ""), replace("two", "/")]));
    let before = studio.read_with(cx, work);
    keys(cx, "f5");
    click(cx, "check-finding-0");
    keys(cx, "delete");
    assert_eq!(studio.read_with(cx, work), before);
    let two = studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        controls["node-two"].bounds.get().center()
    });
    cx.simulate_click(two, Modifiers::default());
    settle(cx);
    studio.read_with(cx, |s, _| assert!(!s.check_open()));
    assert!(cx.debug_bounds("properties-title").is_some());
}

#[gpui::test]
fn a_workflow_in_order_says_so_and_what_is_only_worth_a_look_marks_no_card(
    app: &mut TestAppContext,
) {
    let empty_if = json!({"id":"if","kind":"if","version":2,
        "condition":{"kind":"variable","id":"contract"},"then":[],"else":[]});
    let (studio, cx) = mount(app, json!([empty_if]));
    assert!(cx.debug_bounds("check-count").is_none());
    assert!(cx.debug_bounds("r4-run-check-mark-if").is_none());
    keys(cx, "f5");
    assert!(cx.debug_bounds("r4-run-check-mark-if").is_some());
    assert!(sees(cx, "Nothing to fix, 1 to look at"));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        let next = Document::Editable(Box::new(draft(json!([replace("one", "/")]))));
        s.replace_document(next, "", w, c);
        w.focus(&s.focus, c);
    });
    settle(cx);
    // The smallest window has it as a drawer.
    cx.simulate_resize(size(px(640.), px(430.)));
    settle(cx);
    keys(cx, "f5");
    assert!(sees(cx, "Không có gì cần sửa"));
    let panel = cx.debug_bounds("check-panel").expect("the list");
    assert!(panel.right() <= px(640.) && panel.bottom() <= px(430.));
    cx.update(|w, c| assert!(studio.read(c).check.close.is_focused(w)));
    click(cx, "check-close");
    studio.read_with(cx, |s, _| assert!(!s.check_open()));
    // The list brought the drawer, so the canvas is free again.
    cx.update(|w, c| assert!(!studio.read(c).show_panel(Panel::Properties, w)));
}

#[test]
fn a_long_replacement_is_named_and_a_text_of_spaces_is_not_empty() {
    let mut long = replace("long", "/");
    long["inputs"]["to"] = text(&"a".repeat(MAX_TEXT_BYTES + 1));
    let spaces = json!({"id":"trim","kind":"action","action":"text.trim","version":1,
        "inputs":{"text":text("  ")},"outputs":{"text":"held"}});
    let name = json!({"id":"name","kind":"action","action":"text.sanitize_filename","version":1,
        "inputs":{"text":text("")},"outputs":{"name":"held"}});
    let found = look(&draft(json!([long, spaces, name])), &[]);
    let at: Vec<_> = found
        .iter()
        .map(|one| (one.step.as_ref().unwrap().as_str(), one.field, one.holds()))
        .collect();
    assert_eq!(
        at,
        [("long", Some("to"), true), ("name", Some("text"), false)]
    );
    assert_eq!(found[1].title(Locale::En), "The text is empty");
}

/// The run says which setting it cannot use, and that input opens.
#[test]
fn a_setting_that_cannot_be_used_is_named() {
    let read = json!({"id":"read","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"orders.csv"}},
            "delimiter":text("::")},
        "outputs":{"table":"table"}});
    let found = look(&draft(json!([read])), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].field, Some("delimiter"));
    assert_eq!(
        found[0].title(Locale::En),
        "A setting of this step cannot be used"
    );
}

/// Not only the first step that a run would refuse.
#[gpui::test]
fn every_step_that_a_run_refuses_is_named_at_once(app: &mut TestAppContext) {
    let day = json!({"kind":"literal","value":{"type":"Duration","value":86400000}});
    let wait = json!({"id":"wait","kind":"action","action":"system.wait","version":2,
        "inputs":{"duration":day},"outputs":{}});
    let mut marks = read();
    marks["inputs"]["delimiter"] = text("::");
    let body = json!([replace("gap", ""), marks, wait]);
    let found = look(&draft(body.clone()), &[]);
    let titles: Vec<_> = found.iter().map(|one| one.title(Locale::En)).collect();
    assert_eq!(
        titles,
        [
            "The text to find is empty",
            "A setting of this step cannot be used",
            "The waits are too long"
        ]
    );
    let (studio, cx) = mount(app, body);
    keys(cx, "f5");
    assert!(sees(cx, "3 to fix before it can run"));
    click(cx, "check-open-1");
    assert_eq!(studio.read_with(cx, selected).as_deref(), Some("read"));
}

/// A step in a loop is named itself, and the loop around it is not.
#[test]
fn a_value_that_no_run_can_ask_for_is_named_only_where_it_is_read() {
    let rows = json!({"id":"rows","kind":"for_each",
        "items":"orders","item":"held","body":[log("in")]});
    let yes = json!({"id":"if","kind":"if","version":2,
        "condition":{"kind":"variable","id":"contract"},"then":[rows],"else":[]});
    let at = |body: Wire| {
        let found = look(&draft(body), &[]);
        let steps = found.iter().map(|one| one.step.as_ref().unwrap());
        steps.map(|id| id.as_str().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(at(json!([yes])), ["rows"]);
}

/// Check only asks. A file that it opened would hold it for ever here, a Wait
/// for an hour, and a line in a log or in the list of runs would stay.
#[gpui::test]
fn check_opens_no_file_waits_for_nothing_and_leaves_no_line(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let pipe = folder.path().join("orders.csv");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let read = json!({"id":"read","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":pipe}}},
        "outputs":{"table":"table"}});
    let wait = json!({"id":"wait","kind":"action","action":"system.wait","version":2,
        "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":3600000}}},
        "outputs":{}});
    let log = json!({"id":"log","kind":"action","action":"system.log","version":1,
        "inputs":{"message":text("SECRET")},"outputs":{}});
    let (studio, cx) = mount(app, json!([]));
    let list = crate::run_log::Keeper::open(folder.path().join("list"));
    studio.update(cx, |s, _| s.run_log = Some(list.into()));
    let began = std::time::Instant::now();
    for first in [read, wait, log] {
        let draft = |body: &Wire| draft(json!([body, replace("then", "/")]));
        studio.update_in(cx, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(draft(&first))), "", w, c);
            w.focus(&s.focus, c);
        });
        settle(cx);
        keys(cx, "f5");
        assert!(sees(cx, "Nothing to fix"), "{first}");
        studio.read_with(cx, |s, _| {
            assert_eq!(s.in_memory_generation, 0);
            assert!(s.in_memory.is_none() && s.last_report().is_none());
            let list = s.run_log.as_ref().unwrap();
            assert!(list.flush(Duration::from_secs(10)));
            assert!(list.snapshot().runs.is_empty());
        });
    }
    assert!(began.elapsed() < Duration::from_secs(60));
    assert!(!folder.path().join("list").exists());
}

/// Both lanes of a Try are looked at, and one without steps is named as a Try.
#[test]
fn the_steps_of_a_try_are_looked_at() {
    let tried = |id: &str, body: Wire, catch: Wire| {
        json!({"kind":"try","id":id,"version":1,"attempts":1,"wait_seconds":0,
            "body":body,"catch":catch})
    };
    let found = look(
        &draft(json!([
            tried("nothing", json!([]), json!([])),
            tried(
                "both",
                json!([replace("first", "")]),
                json!([replace("then", "")])
            ),
        ])),
        &[],
    );
    let mut at: Vec<_> = found.iter().map(|one| one.title(Locale::En)).collect();
    at.sort();
    assert_eq!(
        at,
        [
            "The text to find is empty",
            "The text to find is empty",
            "This Try has no steps"
        ]
    );
}

/// The user cannot select a step inside a subflow, so the call is named.
#[test]
fn a_problem_inside_a_subflow_leads_to_the_step_that_calls_it() {
    let mut flow: Wire = serde_json::from_slice(&wire(json!([
        log("first"),
        {"id":"call","kind":"call","version":1,"subflow":"clean","inputs":{},"outputs":{}}
    ])))
    .unwrap();
    flow["subflows"] = json!([{"id":"clean","name":"Clean","layout":{"positions":{}},
        "variables":[{"id":"inner","name":"Inner","type":"Text","scope":"local"}],
        "body":[{"id":"inside","kind":"action","action":"text.replace","version":1,
            "inputs":{"text":text("a/b"),"from":text(""),"to":text("-")},
            "outputs":{"text":"inner"}}]}]);
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
    else {
        panic!("an editable workflow")
    };
    let found = look(&Draft::new(flow), &[]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].step, Some(Id::new("call").unwrap()));
    let title = "Inside the subflow: The text to find is empty";
    assert_eq!(found[0].title(Locale::En), title);
    assert!(found[0].stops() && !found[0].holds());
}

/// Check reports HTTP steps when the platform cannot run them.
#[test]
fn a_step_that_reads_from_the_web_stops_a_run() {
    let get = |id: &str, to: &str| {
        json!({"id":id,"kind":"action","action":"http.request","version":2,
            "inputs":{"host":text("api.example.com"),"path":text("/orders")},
            "outputs":{"text":to}})
    };
    let mut flow: Wire = serde_json::from_slice(&wire(json!([
        get("own", "out"),
        {"id":"call","kind":"call","version":1,"subflow":"get","inputs":{},"outputs":{}}
    ])))
    .unwrap();
    flow["subflows"] = json!([{"id":"get","name":"Get","layout":{"positions":{}},
        "variables":[{"id":"inner","name":"Inner","type":"Text","scope":"local"}],
        "body":[get("inside", "inner")]}]);
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
    else {
        panic!("an editable workflow")
    };
    let draft = Draft::new(flow);
    assert!(look_with_web(&draft, &[], true).is_empty());
    let found = look_with_web(&draft, &[], false);
    let found: Vec<_> = { found.iter() }
        .map(|one| (one.step.as_ref().unwrap().as_str(), one.inside, one.stops()))
        .collect();
    assert_eq!(found, [("own", false, true), ("call", true, true)]);
}

/// A run takes the workflow as it would be saved. One that cannot be saved has
/// to say so here, because no step of it is wrong.
#[test]
fn a_workflow_that_cannot_be_saved_does_not_look_fine() {
    use lensweft_editor::workflow::MAX_JSON_DEPTH;
    use lensweft_editor::{Bindings, Branch, BranchStep, Command, InsertionSlot};
    let levels = (MAX_JSON_DEPTH - 4) / 2;
    let gate = |at: usize| format!("gate{at}");
    let nested = (0..levels).rev().fold(json!([]), |body, at| {
        json!([{"kind":"if","id":gate(at),
            "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
            "then":body,"else":[]}])
    });
    let mut draft = draft(nested);
    let unsavable = |draft: &Draft| {
        let found = look(draft, &[]);
        let found = found
            .into_iter()
            .filter(|one| matches!(one.what, What::Unsavable(_)));
        found.collect::<Vec<_>>()
    };
    assert!(draft.portable_test_wire().is_ok());
    assert_eq!(unsavable(&draft), []);
    let id = |value: &str| Id::new(value).unwrap();
    let action = Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text("a".into()))].into(),
            outputs: [("text".into(), id("held"))].into(),
        },
    );
    let slot = InsertionSlot {
        workflow: draft.document().id().clone(),
        revision: draft.document().revision(),
        scope: (0..levels)
            .map(|at| BranchStep {
                parent: id(&gate(at)),
                branch: Branch::Then,
            })
            .collect(),
        left: None,
        right: None,
    };
    let insert = Command::InsertAction {
        slot,
        node_id: id("inside"),
        action: action.unwrap(),
    };
    draft.workflow_draft_mut().dispatch(insert).unwrap();
    assert!(draft.portable_test_wire().is_err());
    let found = unsavable(&draft);
    assert_eq!(found.len(), 1);
    assert!(found[0].stops() && found[0].step.is_none());
    assert_eq!(
        found[0].title(Locale::En),
        "Too many steps lie inside each other"
    );
    assert_eq!(look(&draft, &[])[0], found[0], "it comes first");
}
