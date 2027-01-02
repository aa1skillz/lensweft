//! A value that the workflow keeps for something a run needs: it is written in
//! Data, and a run uses it without a question.
use super::*;
use lensweft_editor::SavedValue;

/// Trims "Note" into "Footer". "Many", "Day" and "Sure" are used by nothing.
fn asking() -> serde_json::Value {
    json!({
        "schema_version": 1, "workflow_id": "asking", "name": "Asking", "revision": 0,
        "variables": [
            {"id":"footer","name":"Footer","type":"Text","scope":"output"},
            {"id":"note","name":"Note","type":"Text","scope":"input"},
            {"id":"many","name":"Many","type":"Integer","scope":"input"},
            {"id":"day","name":"Day","type":"Date","scope":"input"},
            {"id":"sure","name":"Sure","type":"Boolean","scope":"input"}
        ],
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [{"kind":"action","id":"trim","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"variable","id":"note"}},
            "outputs":{"text":"footer"}}]
    })
}

fn draft_of(wire: &serde_json::Value) -> Document {
    match decode(&serde_json::to_vec(wire).unwrap()).unwrap() {
        OpenedWorkflow::Editable(flow) => Document::Editable(Box::new(Draft::new(flow))),
        OpenedWorkflow::ReadOnly(one) => panic!("{:?}", one.reason()),
    }
}

fn opened(
    app: &mut TestAppContext,
    extent: (f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = mount(app, extent);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(draft_of(&asking()), "", w, c);
        w.focus(&s.focus, c);
    });
    settle(cx);
    click(cx, "data-tab");
    (studio, cx)
}

fn saved(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) -> Option<SavedValue> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        draft.document().saved_value(&id(name)).cloned()
    })
}

fn write(cx: &mut VisualTestContext, text: &str) {
    click(cx, "data-saved");
    keys(cx, "ctrl-a");
    match text {
        "" => keys(cx, "backspace"),
        text => {
            cx.simulate_input(text);
            settle(cx);
        }
    }
}

fn wait(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    for _ in 0..40 {
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(cx);
    }
    panic!("the run did not end");
}

fn footer(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    studio.read_with(cx, |s, _| {
        let outputs = &s.last_report().unwrap().outputs;
        let made = outputs.iter().find(|one| one.0 == id("footer")).unwrap();
        let Value::Text(text) = &made.1 else {
            panic!("a text")
        };
        text.to_string()
    })
}

#[gpui::test]
fn a_run_takes_the_saved_value_and_does_not_ask(app: &mut TestAppContext) {
    for extent in [(1920., 1080.), (1024., 700.), (640., 480.)] {
        let (studio, cx) = opened(app, extent);
        click(cx, "data-item-note");
        assert!(
            says(cx, "runs can ask for it when a step uses this input."),
            "{extent:?}"
        );
        assert!(cx.debug_bounds("data-saved-ask").is_none());
        write(cx, "  paid ");
        keys(cx, "enter");
        // A text is kept as it was written.
        let paid = Some(SavedValue::Text("  paid ".into()));
        assert_eq!(saved(&studio, cx, "note"), paid, "{extent:?}");
        assert!(says(cx, "never put a password here"));
        let ask = cx.debug_bounds("data-saved-ask").unwrap();
        assert!(ask.right() <= px(extent.0) && ask.bottom() <= px(extent.1));
        keys(cx, "ctrl-f5");
        assert!(cx.debug_bounds("runtime-v1-setup-aperture").is_none());
        wait(&studio, cx);
        assert_eq!(footer(&studio, cx), "paid");
        // Undo, and it is asked for again.
        studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
        settle(cx);
        keys(cx, "ctrl-z");
        assert_eq!(saved(&studio, cx, "note"), None);
        // A press right after a run is taken as the second half of a double one.
        cx.executor().advance_clock(Duration::from_secs(2));
        keys(cx, "ctrl-f5");
        assert!(cx.debug_bounds("runtime-v1-setup-aperture").is_some());
    }
}

#[gpui::test]
fn what_is_being_written_is_what_the_run_takes(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    click(cx, "data-item-note");
    write(cx, "new");
    // No Enter before it: the key of Run, and the button, keep it first.
    keys(cx, "ctrl-f5");
    wait(&studio, cx);
    assert_eq!(footer(&studio, cx), "new");
    assert_eq!(
        saved(&studio, cx, "note"),
        Some(SavedValue::Text("new".into()))
    );
}

#[gpui::test]
fn a_wrong_value_stays_to_be_repaired_and_nothing_runs(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    for (item, wrong, words, right, kept) in [
        (
            "data-item-many",
            "2 5",
            "Enter a whole number",
            " 25 ",
            SavedValue::Integer(25),
        ),
        (
            "data-item-day",
            "31/12/2026",
            "Enter a valid date",
            "2026-12-31",
            SavedValue::Date(lensweft_editor::Date::from_wire("2026-12-31").unwrap()),
        ),
    ] {
        let name = item.trim_start_matches("data-item-");
        click(cx, item);
        write(cx, wrong);
        keys(cx, "enter");
        assert!(cx.debug_bounds("data-saved-wrong").is_some(), "{item}");
        assert!(says(cx, words));
        assert_eq!(saved(&studio, cx, name), None);
        keys(cx, "ctrl-f5");
        assert!(cx.debug_bounds("runtime-v1-setup-aperture").is_none());
        assert!(studio.read_with(cx, |s, _| s.last_report().is_none()));
        // The message is about what was there, not about what is written now.
        write(cx, right);
        assert!(cx.debug_bounds("data-saved-wrong").is_none());
        keys(cx, "enter");
        assert_eq!(saved(&studio, cx, name), Some(kept));
        // Escape brings back what the file has.
        write(cx, "x");
        keys(cx, "escape");
        assert!(cx.debug_bounds("data-saved-wrong").is_none());
        assert!(studio.read_with(cx, |s, _| s.data_open()));
        assert_eq!(chosen(&studio, cx).as_deref(), Some(name));
    }
}

#[gpui::test]
fn another_choice_keeps_it_and_ask_each_time_takes_it_away(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    click(cx, "data-item-many");
    write(cx, "7");
    click(cx, "data-item-sure");
    assert_eq!(saved(&studio, cx, "many"), Some(SavedValue::Integer(7)));
    assert!(cx.debug_bounds("data-saved").is_none());
    click(cx, "data-saved-no");
    assert_eq!(saved(&studio, cx, "sure"), Some(SavedValue::Boolean(false)));
    click(cx, "data-saved-yes");
    assert_eq!(saved(&studio, cx, "sure"), Some(SavedValue::Boolean(true)));
    click(cx, "data-saved-ask");
    assert_eq!(saved(&studio, cx, "sure"), None);
    // Leaving the page keeps it too, and an empty field asks again.
    click(cx, "data-item-many");
    write(cx, "");
    click(cx, "toggle-actions");
    assert!(cx.debug_bounds("data-page").is_none());
    assert_eq!(saved(&studio, cx, "many"), None);
}

#[gpui::test]
fn the_value_is_seen_in_the_list_and_never_read_out(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1920., 1080.));
    click(cx, "data-item-note");
    write(cx, "C:\\Private\\plan.csv");
    keys(cx, "enter");
    click(cx, "data-item-footer");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("footer"));
    assert!(saved(&studio, cx, "note").is_some());
    assert!(says(cx, "Saved values"));
    assert!(says(cx, "saved in the workflow"));
    assert!(!says(cx, "plan.csv"));
    // What makes no value of its own has no field for one.
    assert!(cx.debug_bounds("data-saved").is_none());
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        c.notify();
    });
    settle(cx);
    click(cx, "data-item-note");
    assert!(says(cx, "Giá trị lưu sẵn") && says(cx, "đừng để mật khẩu"));
}

#[gpui::test]
fn a_run_that_asks_names_what_it_does_not_ask(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    // One has a value in the file, and a second step uses one that has none.
    let mut wire = asking();
    wire["variables"][1]["default"] = json!({"type":"Text","value":"paid"});
    let step = json!({"kind":"if","id":"when","version":2,
        "condition":{"kind":"variable","id":"sure"},"then":[],"else":[]});
    wire["body"].as_array_mut().unwrap().push(step);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(draft_of(&wire), "", w, c);
        w.focus(&s.focus, c);
    });
    settle(cx);
    keys(cx, "ctrl-f5");
    assert!(cx.debug_bounds("runtime-v1-setup-aperture").is_some());
    assert!(cx.debug_bounds("run-not-asked").is_some());
    assert!(says(cx, "Saved in the workflow, not asked: Note"));
    assert!(!says(cx, "paid"));
}

#[gpui::test]
fn a_new_one_that_is_given_gets_its_value_next(app: &mut TestAppContext) {
    for extent in [(1440., 900.), (640., 480.)] {
        let (studio, cx) = opened(app, extent);
        click(cx, "data-new");
        cx.simulate_input("Limit");
        settle(cx);
        click(cx, "data-name-asks");
        click(cx, "data-name-keep");
        cx.simulate_input("ten");
        settle(cx);
        keys(cx, "enter");
        let new = chosen(&studio, cx).unwrap();
        assert_eq!(
            saved(&studio, cx, &new),
            Some(SavedValue::Text("ten".into())),
            "{extent:?}"
        );
    }
}

#[gpui::test]
fn what_cannot_be_kept_holds_everything_until_it_is_repaired(app: &mut TestAppContext) {
    for extent in [(1920., 1080.), (640., 480.)] {
        let (studio, cx) = opened(app, extent);
        click(cx, "data-item-many");
        write(cx, "2 5");
        let held = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
            assert_eq!(chosen(studio, cx).as_deref(), Some("many"), "{extent:?}");
            assert!(cx.debug_bounds("data-saved-wrong").is_some(), "{extent:?}");
            let text = studio.read_with(cx, |s, c| {
                let page = s.data.0.as_ref().unwrap();
                page.saved.as_ref().unwrap().text(c)
            });
            assert_eq!(text, "2 5");
        };
        studio.update_in(cx, |s, w, c| s.choose_data(&id("day"), w, c));
        settle(cx);
        held(&studio, cx);
        click(cx, "toggle-actions");
        held(&studio, cx);
        click(cx, "actions-tab");
        held(&studio, cx);
        // The window asks before it drops it.
        assert!(!studio.update_in(cx, |s, w, c| s.should_close(w, c)));
    }
}

#[gpui::test]
fn undo_in_the_field_takes_back_only_what_is_being_written(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    click(cx, "data-item-many");
    write(cx, "7");
    keys(cx, "enter");
    write(cx, "30");
    keys(cx, "ctrl-z");
    let seven = Some(SavedValue::Integer(7));
    assert_eq!(saved(&studio, cx, "many"), seven);
    let text = studio.read_with(cx, |s, c| {
        let page = s.data.0.as_ref().unwrap();
        page.saved.as_ref().unwrap().text(c)
    });
    assert_eq!(text, "7");
    // Nothing is being written now, so the next one is for the workflow.
    keys(cx, "ctrl-z");
    assert_eq!(saved(&studio, cx, "many"), None);
    keys(cx, "ctrl-shift-z");
    assert_eq!(saved(&studio, cx, "many"), seven);
}

#[gpui::test]
fn hidden_saved_input_can_be_cleared_without_disclosing_it(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    click(cx, "data-item-note");
    write(cx, "CANARY918");
    keys(cx, "enter");
    click(cx, "data-rename");
    cx.simulate_input("API token");
    settle(cx);
    keys(cx, "enter");
    assert!(saved(&studio, cx, "note").is_some());
    assert!(!says(cx, "CANARY918"));
    assert!(cx.debug_bounds("data-saved").is_none());
    studio.update_in(cx, |s, w, c| {
        w.focus(
            &s.data.0.as_ref().unwrap().saved.as_ref().unwrap().first(c),
            c,
        )
    });
    settle(cx);
    keys(cx, "enter");
    cx.update(|w, c| {
        assert!(
            studio
                .read(c)
                .data
                .0
                .as_ref()
                .unwrap()
                .items
                .iter()
                .any(|(item, f)| *item == id("note") && f.is_focused(w))
        )
    });
    assert_eq!(saved(&studio, cx, "note"), None);
    keys(cx, "ctrl-z");
    assert!(saved(&studio, cx, "note").is_some());
    assert!(!says(cx, "CANARY918"));
}

#[gpui::test]
fn changed_input_shows_current_default_separately_from_last_answer(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    click(cx, "data-item-note");
    write(cx, "500");
    keys(cx, "enter ctrl-f5");
    wait(&studio, cx);
    studio.update_in(cx, |s, w, c| {
        s.results
            .as_mut()
            .unwrap()
            .give_answers(vec![run_results::SentInput::capture(
                id("note"),
                "Note",
                "Text",
                "500",
            )]);
        s.bring_data(w, c);
    });
    settle(cx);
    look_at(cx, "data-item-note");
    write(cx, "700");
    keys(cx, "enter");
    assert_eq!(
        saved(&studio, cx, "note"),
        Some(SavedValue::Text("700".into()))
    );
    assert!(says(cx, "700") && says(cx, "500"));
    assert!(cx.debug_bounds("data-old-row-note").is_none());
    assert!(cx.debug_bounds("data-last-clock").is_some());
    click(cx, "data-explore");
    assert!(says(cx, "700") && says(cx, "500"));
}

#[gpui::test]
fn saved_json_is_preserved_without_reopening_its_private_source(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, (1440., 900.));
    click(cx, "data-item-note");
    let raw = r#"{"name":"Authorization","value":"Bearer CANARY918"}"#;
    write(cx, raw);
    keys(cx, "enter");
    assert_eq!(
        saved(&studio, cx, "note"),
        Some(SavedValue::Text(raw.into()))
    );
    assert!(cx.debug_bounds("data-saved").is_none());
    assert!(!says(cx, "CANARY918"));
    click(cx, "data-explore");
    assert!(!says(cx, "CANARY918"));
}
