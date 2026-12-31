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
    let flow = include_bytes!("../samples/order-check.lwflow");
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
        assert_eq!(several, if show_all { &kept[..] } else { &kept[2..] });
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
