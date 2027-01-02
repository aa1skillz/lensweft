//! A step is filled in, read and changed in one place: the right panel.
use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }
    cx.run_until_parked();
}

/// Two typed texts, a question with two arms, and a step after it.
fn open(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(gpui::size(px(1920.), px(1080.)));
    let flow = include_bytes!("fixtures/order-check.lwflow");
    let Ok(OpenedWorkflow::Editable(flow)) = decode(flow) else {
        panic!("the sample stays editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        let draft = Document::Editable(Box::new(Draft::new(flow)));
        s.replace_document(draft, "Order check", w, c);
        w.activate_window();
        c.notify();
    });
    frame(cx);
    (studio, cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector);
    let bounds = bounds.unwrap_or_else(|| panic!("{selector} is on the screen"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    frame(cx);
}

fn card(studio: &Entity<Studio>, cx: &mut VisualTestContext, card: &str) {
    let at = studio.read_with(cx, |s, _| s.canvas_controls.borrow()[card].bounds.get());
    cx.simulate_click(at.center(), Modifiers::default());
    frame(cx);
}

fn chosen(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<String> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable()?;
        Some(draft.selected.as_ref()?.as_str().to_owned())
    })
}

fn bytes(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<u8> {
    studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
}

/// The text that the first step trims.
fn typed(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str) -> String {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action { action, .. }) = draft.node(&Id::new(step).unwrap()) else {
            panic!("an action");
        };
        let Action::Catalog(action) = action else {
            panic!("a catalog action");
        };
        match &action.bindings().inputs["text"] {
            lensweft_editor::Input::Text(text) => text.clone(),
            other => panic!("typed text, not {other:?}"),
        }
    })
}

/// Go into the first field of the chosen step and type at its end.
fn type_into(studio: &Entity<Studio>, cx: &mut VisualTestContext, words: &str) {
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    frame(cx);
    cx.simulate_input(words);
    frame(cx);
}

#[gpui::test]
fn a_chosen_step_shows_its_form_and_looking_at_it_blocks_nothing(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    let before = bytes(&studio, cx);
    for (card, id) in [
        ("node-a", "a"),
        ("node-g", "g"),
        ("node-e", "e"),
        ("node-b", "b"),
    ] {
        self::card(&studio, cx, card);
        assert_eq!(chosen(&studio, cx).as_deref(), Some(id));
        studio.update_in(cx, |s, w, c| {
            assert!(s.shows_step_form(), "{id} shows its form");
            assert!(!s.form_waits(c) && !s.blocked(c), "{id} blocks nothing");
            assert!(!s.picker.as_ref().unwrap().changed(c), "{id} is as saved");
            assert!(!s.step_form_has_keys(w, c), "the keyboard stays outside");
        });
        // One panel, and no second place with the same fields in it.
        assert!(cx.debug_bounds("properties-head").is_some());
        let forms = ["insert-picker", "table-form"].map(|form| cx.debug_bounds(form).is_some());
        assert!(forms[0] != forms[1], "one form, not two: {forms:?}");
        for other in ["form-foot", "form-head", "ghost-card", "step-only-shown"] {
            assert!(cx.debug_bounds(other).is_none(), "{other} beside {id}");
        }
    }
    assert!(bytes(&studio, cx) == before);
    // The canvas without a chosen step has no form.
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = None;
        c.notify();
    });
    frame(cx);
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
}

#[gpui::test]
fn a_plain_field_is_kept_when_somebody_leaves_it(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    card(&studio, cx, "node-a");
    let before = bytes(&studio, cx);
    type_into(&studio, cx, "x");
    assert!(
        bytes(&studio, cx) == before,
        "nothing is written while typing"
    );
    assert!(cx.debug_bounds("form-foot").is_none(), "it needs no Apply");
    // The press keeps the text, and goes where it was meant to go.
    card(&studio, cx, "node-e");
    assert_eq!(typed(&studio, cx, "a"), " North x");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("e"));
    assert!(studio.read_with(cx, |s, _| s.shows_step_form()));
    // One edit, so one undo.
    cx.simulate_keystrokes("ctrl-z");
    frame(cx);
    assert!(typed(&studio, cx, "a") == " North ");
    studio.read_with(cx, |s, _| {
        assert!(!s.document.editable().unwrap().editor().can_undo());
    });
}

#[gpui::test]
fn escape_takes_back_what_was_typed(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    card(&studio, cx, "node-a");
    let before = bytes(&studio, cx);
    type_into(&studio, cx, "x");
    cx.simulate_keystrokes("escape");
    frame(cx);
    assert!(bytes(&studio, cx) == before);
    assert_eq!(chosen(&studio, cx).as_deref(), Some("a"));
    studio.read_with(cx, |s, c| {
        assert!(s.shows_step_form() && !s.picker.as_ref().unwrap().changed(c));
    });
}

#[gpui::test]
fn a_text_that_cannot_be_kept_holds_the_form_and_says_why(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    card(&studio, cx, "node-a");
    let before = bytes(&studio, cx);
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    frame(cx);
    cx.simulate_keystrokes("ctrl-a backspace");
    frame(cx);
    card(&studio, cx, "node-e");
    assert!(bytes(&studio, cx) == before);
    assert_eq!(chosen(&studio, cx).as_deref(), Some("a"));
    studio.read_with(cx, |s, _| {
        assert!(s.shows_step_form());
        assert!(s.picker.as_ref().unwrap().error.is_some());
    });
}

#[gpui::test]
fn a_form_that_belongs_together_asks_before_it_is_left(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    card(&studio, cx, "node-g");
    let before = bytes(&studio, cx);
    assert!(
        cx.debug_bounds("form-foot").is_none(),
        "nothing to apply yet"
    );
    click(cx, "condition-add-rule");
    assert!(cx.debug_bounds("form-foot").is_some(), "Cancel and Apply");
    studio.read_with(cx, |s, c| assert!(s.form_waits(c)));
    card(&studio, cx, "node-e");
    assert!(cx.debug_bounds("form-leave-question").is_some());
    assert_eq!(chosen(&studio, cx).as_deref(), Some("g"));
    click(cx, "form-discard");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("e"));
    assert!(bytes(&studio, cx) == before);
    assert!(studio.read_with(cx, |s, c| s.shows_step_form() && !s.form_waits(c)));
}

#[gpui::test]
fn the_list_has_every_action_once_and_none_that_cannot_be_added(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    for show_all in [false, true] {
        let rows = studio.update(cx, |s, c| {
            s.library_show_all = show_all;
            s.library_results(c)
        });
        assert!(rows.iter().all(|entry| entry.can_insert()));
        for locale in [Locale::En, Locale::Vi] {
            let mut names: Vec<_> = { rows.iter() }
                .map(|entry| locale.label(entry.title))
                .collect();
            let all = names.len();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), all, "two rows with one name in {locale:?}");
        }
        // The versions with a job of their own have a name of their own too.
        let mut several: Vec<_> = { rows.iter() }
            .filter(|entry| rows.iter().filter(|other| other.id == entry.id).count() > 1)
            .map(|entry| (entry.id, entry.version))
            .collect();
        several.sort();
        let kept = [
            ("http.request", 2),
            ("http.request", 3),
            ("var.set", 2),
            ("var.set", 3),
        ];
        // Windows can run the two versions of the web request, so they are in
        // the list from the start there.
        let all = show_all || cfg!(windows);
        assert_eq!(several, if all { &kept[..] } else { &kept[2..] });
    }
}

/// A workflow file without its revision, which an undo counts on.
fn steps(bytes: &[u8]) -> serde_json::Value {
    let mut flow: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    flow["revision"] = 0.into();
    flow
}

/// Whether anything of a form that adds a step is on the screen.
fn traces(cx: &mut VisualTestContext) -> [bool; 4] {
    ["insert-picker", "table-form", "form-foot", "ghost-card"]
        .map(|part| cx.debug_bounds(part).is_some())
}

#[gpui::test]
fn every_action_opens_one_form_in_the_panel_and_escape_leaves_no_trace(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    let mut before = bytes(&studio, cx);
    let actions = studio.update(cx, |s, c| {
        s.library_show_all = true;
        s.library_results(c)
    });
    assert!(actions.len() > 80);
    for entry in actions {
        let name = format!("{} version {}", entry.id, entry.version);
        studio.update_in(cx, |s, w, c| {
            let draft = s.document.editable_mut().unwrap();
            draft.selected = Some(Id::new("b").unwrap());
            let target = draft.target_after_selection();
            w.focus(&s.focus, c);
            s.stage_entry(entry, target, w, c);
        });
        frame(cx);
        let adds = studio.read_with(cx, |s, _| s.picker.as_ref().is_some_and(Picker::adds));
        if !adds {
            // Nothing in it has to be filled in, so it is there at once, as
            // one edit. What needs a loop says so.
            assert!(
                !entry.uses_binding_form() && !entry.compares_tables(),
                "{name}"
            );
            studio.update_in(cx, |s, w, c| {
                assert!(s.document.editable().unwrap().editor().undo_depth() <= 1);
                w.focus(&s.focus, c);
            });
            frame(cx);
            if bytes(&studio, cx) != before {
                cx.simulate_keystrokes("ctrl-z");
                frame(cx);
            }
            assert!(
                steps(&bytes(&studio, cx)) == steps(&before),
                "{name}: one undo"
            );
            before = bytes(&studio, cx);
            continue;
        }
        // The form opens also when something it needs is not there yet.
        let searching = studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().searching());
        if searching {
            // The search says in one line what has to be there first.
            let waits = ["excel.read_range", "excel.close", "data.join"];
            assert!(waits.contains(&entry.id), "{name}");
            studio.read_with(cx, |s, _| {
                assert!(s.picker.as_ref().unwrap().error.is_some(), "{name}");
            });
            cx.simulate_keystrokes("escape escape");
            frame(cx);
            assert!(bytes(&studio, cx) == before, "{name}: no trace");
            continue;
        }
        let there = traces(cx);
        assert!(there[0] != there[1], "{name}: one form, {there:?}");
        assert!(there[3], "{name}: a card where the step goes");
        assert!(
            cx.debug_bounds("properties-head").is_none(),
            "{name}: one head"
        );
        let (form, end) = studio.update_in(cx, |s, w, _| (s.form_bounds(w), w.viewport_size()));
        assert!(
            form.left() > end.width / 2. && form.bottom() <= end.height,
            "{name}"
        );
        assert!(
            form.size.height > end.height * 0.8,
            "{name}: at full height"
        );
        // Both buttons are in sight, however many fields there are.
        let foot = cx.debug_bounds("form-foot");
        let foot = foot.unwrap_or_else(|| panic!("{name}: Cancel and Add"));
        assert!(
            form.contains(&foot.center()),
            "{name}: {foot:?} in {form:?}"
        );
        assert!(
            foot.bottom() <= form.bottom(),
            "{name}: {foot:?} in {form:?}"
        );
        assert!(bytes(&studio, cx) == before, "{name}: nothing before Add");
        for _ in 0..3 {
            if studio.read_with(cx, |s, _| s.picker.as_ref().is_some_and(Picker::adds)) {
                cx.simulate_keystrokes("escape");
                frame(cx);
            }
        }
        studio.read_with(cx, |s, _| {
            assert!(
                !s.picker.as_ref().is_some_and(Picker::adds),
                "{name}: closed"
            );
            assert!(
                !s.document.editable().unwrap().editor().can_undo(),
                "{name}"
            );
        });
        assert!(
            !traces(cx)[3] && bytes(&studio, cx) == before,
            "{name}: no trace"
        );
    }
}

/// Menus, commands and settings are above the form of the chosen step, and a
/// press on that form closes a menu as a press on the canvas does.
#[gpui::test]
fn a_menu_opens_over_the_form_of_the_chosen_step(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    card(&studio, cx, "node-a");
    click(cx, "properties-menu");
    assert!(studio.read_with(cx, |s, _| s.menu == Some(Menu::Step)));
    // What the menu shows can be pressed where it lies over the form.
    let entry = cx.debug_bounds("step.about").expect("About this action");
    let form = cx.debug_bounds("insert-picker").unwrap();
    assert!(form.contains(&entry.center()));
    cx.simulate_click(entry.center(), Modifiers::default());
    frame(cx);
    studio.read_with(cx, |s, _| assert!(s.menu.is_none() && s.shows_step_form()));
    assert!(cx.debug_bounds("step-details").is_some());

    click(cx, "properties-menu");
    let form = cx.debug_bounds("insert-picker").unwrap();
    let low = gpui::point(form.center().x, form.bottom() - px(40.));
    cx.simulate_click(low, Modifiers::default());
    frame(cx);
    studio.read_with(cx, |s, _| assert!(s.menu.is_none() && s.shows_step_form()));
}

/// A file that is read, a loop over its rows, and enough steps after it that the
/// last ones are out of view.
fn with_rows<'a>(
    app: &'a mut TestAppContext,
    file: &std::path::Path,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    std::fs::write(file, "Region,Item\nNorth,Tea\nSouth,Cup\n").unwrap();
    let text = |id: String| serde_json::json!({"id":id,"name":id,"type":"Text","scope":"local"});
    let mut variables = vec![
        serde_json::json!({"id":"orders","name":"Orders","type":"DataTable","scope":"local"}),
        text("row".into()),
        text("what".into()),
    ];
    let mut body = vec![
        serde_json::json!({"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":file}}},
            "outputs":{"table":"orders"}}),
        serde_json::json!({"id":"every","kind":"for_each","version":2,"items":"orders",
            "item":"row","cells":[{"item":"what","column":{"table_id":"orders",
            "provider_id":"p","schema_id":"s","schema_revision":"r",
            "column_id":"column_p_0000000000000001:Item"}}],
            "body":[{"id":"log","kind":"action","action":"system.log","version":1,
                "inputs":{"message":{"kind":"variable","id":"what"}},"outputs":{}}]}),
    ];
    for at in 0..12 {
        variables.push(text(format!("t{at}")));
        body.push(serde_json::json!({"id":format!("s{at}"),"kind":"action",
            "action":"text.trim","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"x"}}},
            "outputs":{"text":format!("t{at}")}}));
    }
    let flow = serde_json::json!({"schema_version":1,"workflow_id":"rows","name":"Rows",
        "revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,"body":body});
    let (studio, cx) = open(app);
    let saved = file.with_extension("lwflow");
    std::fs::write(&saved, serde_json::to_vec(&flow).unwrap()).unwrap();
    let draft = Document::open(saved).unwrap();
    assert!(draft.editable().is_some());
    studio.update_in(cx, |s, w, c| {
        s.replace_document(draft, "Rows", w, c);
        c.notify();
    });
    cx.simulate_resize(gpui::size(px(1366.), px(768.)));
    frame(cx);
    (studio, cx)
}

fn choose(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str) {
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new(step).unwrap());
        c.notify();
    });
    frame(cx);
}

/// Open the form that adds this action after the chosen step.
fn add(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str) {
    let entry = crate::catalog::registered_entry(id, 1).expect("the action is there");
    studio.update_in(cx, |s, w, c| {
        let target = s.document.editable().unwrap().target_after_selection();
        s.stage_entry(entry, target, w, c);
    });
    frame(cx);
}

/// The search for an action opens beside the chosen step: the panel goes on
/// showing the same form, not an older list of the values.
#[gpui::test]
fn the_form_stays_in_the_panel_while_an_action_is_looked_for(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = with_rows(app, &dir.path().join("orders.csv"));
    for step in ["s1", "read"] {
        choose(&studio, cx, step);
        let head = cx.debug_bounds("properties-scroll").unwrap();
        assert!(studio.read_with(cx, |s, _| s.shows_step_form()));
        cx.update(|w, c| w.focus(&studio.read(c).focus.clone(), c));
        cx.simulate_keystrokes("a");
        frame(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.picker.as_ref().unwrap().only_searches() && s.form_lies_behind());
        });
        assert_eq!(cx.debug_bounds("properties-scroll"), Some(head), "{step}");
        // It is only shown: a press there closes the search and does no more.
        cx.simulate_click(head.center(), gpui::Modifiers::default());
        frame(cx);
        assert!(studio.read_with(cx, |s, _| s.shows_step_form() && !s.form_lies_behind()));
    }
}

/// The card is in the part of the workflow that nothing lies over.
fn in_view(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str) -> bool {
    // The workflow moves there, and does not jump.
    for _ in 0..40 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.update(|w, c| w.simulate_next_frame(c));
        frame(cx);
    }
    studio.read_with(cx, |s, _| {
        let card = s.canvas_controls.borrow()[&format!("node-{step}")]
            .bounds
            .get();
        let view = s.clear_view();
        view.contains(&card.origin) && view.contains(&card.bottom_right())
    })
}

#[gpui::test]
fn enter_goes_into_the_first_field_that_is_on_the_screen(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = with_rows(app, &folder.path().join("orders.csv"));
    for step in ["read", "every", "s0"] {
        choose(&studio, cx, step);
        let card = studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            controls[&format!("node-{step}")].focus.clone()
        });
        cx.update(|w, c| w.focus(&card, c));
        cx.simulate_keystrokes("enter");
        // A button is pressed when the key is let go.
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        frame(cx);
        cx.update(|w, c| {
            let keys = w.focused(c).expect("something has the keyboard");
            assert!(keys.is_rendered(w), "{step}: on the screen");
            assert!(studio.read(c).step_form_has_keys(w, c), "{step}");
        });
        cx.simulate_keystrokes("escape");
        frame(cx);
    }
}

/// Tab goes from the first field to the button for the rows, and never to a
/// control that is not on the screen.
#[gpui::test]
fn tab_goes_through_the_form_of_the_chosen_step(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = with_rows(app, &folder.path().join("orders.csv"));
    for (step, fields) in [("read", 6), ("every", 4), ("s0", 2)] {
        choose(&studio, cx, step);
        studio.update_in(cx, |s, w, c| s.edit_step(w, c));
        frame(cx);
        let mut seen = 0;
        while studio.update_in(cx, |s, w, c| s.step_form_has_keys(w, c)) {
            seen += 1;
            assert!(seen < 20, "{step}: the way out of the form");
            cx.simulate_keystrokes("tab");
            frame(cx);
            cx.update(|w, c| {
                let keys = w.focused(c).expect("something has the keyboard");
                assert!(keys.is_rendered(w), "{step}: after {seen}");
            });
        }
        assert!(seen >= fields, "{step}: {seen} controls");
    }
}

#[gpui::test]
fn editing_a_step_brings_its_card_into_view(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = with_rows(app, &folder.path().join("orders.csv"));
    choose(&studio, cx, "s11");
    assert!(!in_view(&studio, cx, "s11"), "it starts out of view");
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    frame(cx);
    assert!(in_view(&studio, cx, "s11"));
}

/// Before there are rows the fields stand alone, with one button. The rows take
/// their room at the left, and the card of the step stays in view.
#[gpui::test]
fn the_form_is_narrow_until_there_are_rows(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    // Windows may give the folder by its short name, which is never read.
    let real = folder.path().canonicalize().unwrap();
    let real = real.to_str().unwrap().trim_start_matches(r"\\?\");
    let (studio, cx) = with_rows(app, &std::path::Path::new(real).join("orders.csv"));
    choose(&studio, cx, "read");
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    frame(cx);
    let narrow = cx.debug_bounds("table-form").unwrap();
    assert_eq!(narrow.size.width, px(340.));
    assert!(cx.debug_bounds("table-form-side").is_none());
    assert!(
        cx.debug_bounds("run-file-confirm-0").is_none(),
        "one button"
    );

    click(cx, "table-form-see-rows");
    cx.executor().allow_parking();
    for _ in 0..200 {
        if cx.debug_bounds("table-form-total").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        frame(cx);
    }
    let wide = cx.debug_bounds("table-form").unwrap();
    assert!(cx.debug_bounds("table-form-side").is_some(), "the rows");
    assert_eq!(wide.right(), narrow.right(), "it grows to the left");
    assert!(wide.size.width > narrow.size.width);
    assert!(cx.debug_bounds("table-form-see-rows").is_none());
    assert!(in_view(&studio, cx, "read"), "beside the wide form");
}

#[gpui::test]
fn while_a_step_is_added_only_its_card_is_marked(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    let marked = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let chosen = draft.selected.as_ref().expect("a step is chosen");
            s.marks_step(draft, chosen)
        })
    };
    card(&studio, cx, "node-a");
    assert!(marked(&studio, cx));
    add(&studio, cx, "text.trim");
    assert!(cx.debug_bounds("ghost-card").is_some());
    assert!(!marked(&studio, cx), "two cards never look chosen");
    cx.simulate_input("x");
    click(cx, "commit-insert");
    assert!(cx.debug_bounds("ghost-card").is_none());
    assert!(marked(&studio, cx), "the new step");
    // The card and the form show it. Only a screen reader is told.
    assert!(cx.debug_bounds("studio-status").is_none());
    assert!(cx.debug_bounds("studio-heard").is_some());
}

#[gpui::test]
fn a_loop_without_a_list_goes_to_the_step_that_makes_one(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    card(&studio, cx, "node-a");
    add(&studio, cx, crate::catalog::LOOP_ID);
    assert!(cx.debug_bounds("loop-no-list").is_some());
    click(cx, "add-first-0");
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().expect("the form of the other step");
        let Phase::Bindings(form) = &picker.phase else {
            panic!("a form with fields");
        };
        assert_eq!(form.entry().id, "text.split");
        assert!(picker.adds());
    });
}

/// What a drop says without any form, when its place is out of date.
fn stale_place(studio: &Studio) -> &'static str {
    let draft = studio.document.editable().unwrap();
    let old = draft.document().revision() - 1;
    let refused = draft.drop_target(draft.root().target(0), old);
    studio
        .locale
        .label(refused.err().expect("an old place is refused"))
}

/// The place after the chosen step is named by a drop like any other one: it
/// can be out of date, and it wins over the place of the form that adds.
#[gpui::test]
fn a_drop_after_the_chosen_step_is_still_a_drop(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    card(&studio, cx, "node-a");
    studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable().unwrap();
        // The gap was drawn again after the drag began.
        let (old, place) = (
            draft.document().revision() - 1,
            draft.target_after_selection(),
        );
        s.configure_library_entry(&LOG, old, Some(place), w, c);
    });
    frame(cx);
    studio.read_with(cx, |s, _| {
        assert!(!s.picker.as_ref().is_some_and(Picker::adds));
        assert!(s.error);
        assert_eq!(s.status_text().as_ref(), stale_place(s));
    });

    let drop = |studio: &Entity<Studio>, cx: &mut VisualTestContext, start: bool| {
        studio.update_in(cx, |s, w, c| {
            let draft = s.document.editable().unwrap();
            let place = match start {
                true => draft.root().target(0),
                false => draft.target_after_selection(),
            };
            let revision = draft.document().revision();
            s.configure_library_entry(&LOG, revision, Some(place), w, c);
        });
        frame(cx);
    };
    drop(&studio, cx, true);
    drop(&studio, cx, false);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let after = draft.target_after_selection().slot;
        assert_ne!(after, draft.root().target(0).slot);
        let picker = s.picker.as_ref().filter(|picker| picker.adds());
        assert_eq!(picker.expect("a form that adds").target.slot, after);
    });
}

/// Every drop over an open form, whatever the form holds: a place that is not
/// there any more says so, and the step never goes to another one.
#[gpui::test]
fn a_named_place_is_the_one_or_says_why_not(app: &mut TestAppContext) {
    for (chosen_card, types, after_selection) in [
        (None, false, false),
        (Some("node-a"), false, false),
        (Some("node-a"), true, false),
        (Some("node-a"), true, true),
    ] {
        let what = format!("{chosen_card:?}, typed {types}, after selection {after_selection}");
        let (studio, cx) = open(app);
        if let Some(name) = chosen_card {
            card(&studio, cx, name);
        }
        let destination = |draft: &Draft| {
            if after_selection {
                draft.target_after_selection()
            } else {
                draft.root().target(0)
            }
        };
        let drop = |studio: &Entity<Studio>, cx: &mut VisualTestContext, late: bool| {
            studio.update_in(cx, |s, w, c| {
                let draft = s.document.editable_mut().unwrap();
                let (revision, place) = (draft.document().revision(), destination(draft));
                if late {
                    // Somebody changes the workflow while the mouse is down.
                    let end = draft.root().target(draft.root().nodes.len());
                    let before = draft.selected.clone();
                    draft.insert(&end, &LOG, "late").unwrap();
                    draft.selected = before;
                }
                s.configure_library_entry(&LOG, revision, Some(place), w, c);
            });
            frame(cx);
        };
        if types {
            type_into(&studio, cx, "x");
        }
        drop(&studio, cx, false);
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().filter(|picker| picker.adds());
            let picker = picker.unwrap_or_else(|| panic!("{what}: a form that adds"));
            let draft = s.document.editable().unwrap();
            assert_eq!(picker.target.slot, destination(draft).slot, "{what}");
        });
        if chosen_card.is_some() {
            let text = if types { " North x" } else { " North " };
            assert_eq!(typed(&studio, cx, "a"), text, "{what}");
        }
        cx.simulate_keystrokes("escape");
        frame(cx);

        if types {
            card(&studio, cx, "node-a");
            type_into(&studio, cx, "y");
        }
        drop(&studio, cx, true);
        studio.read_with(cx, |s, _| {
            let adds = s.picker.as_ref().is_some_and(Picker::adds);
            assert!(!adds, "{what}: it would go to another place");
            let stale = stale_place(s);
            assert!(s.error, "{what}");
            assert_eq!(s.status_text().as_ref(), stale, "{what}");
        });
    }
}
