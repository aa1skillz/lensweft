//! Independent review of in-place editing: one press or key from an open field
//! must do what it does from a closed one, with the value on screen.
use super::*;

/// The value typed into Trim's Text field, which is the third step.
fn typed(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Value {
    value(studio, cx, 2, "text")
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.simulate_next_frame(app);
            w.refresh();
            w.draw(app).clear(app);
        });
    }
    cx.run_until_parked();
}

fn running(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> bool {
    studio.read_with(cx, |s, _| s.in_memory.is_some())
}

#[gpui::test]
fn review5_run_button_works_from_a_closed_field(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    press(cx, "runtime-v1-run");
    assert!(running(&studio, cx), "control: one click opens Run");
}

#[gpui::test]
fn review5_one_click_on_run_from_an_unchanged_field_runs(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    click_row(&studio, cx, 0);
    press(cx, "runtime-v1-run");
    assert!(closed(&studio, cx));
    assert!(running(&studio, cx), "the click on Run was swallowed");
}

#[gpui::test]
fn review5_one_click_on_run_from_a_changed_field_runs_the_value(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    click_row(&studio, cx, 0);
    replace(cx, "on screen");
    press(cx, "runtime-v1-run");
    assert_eq!(typed(&studio, cx), json!("on screen"));
    assert!(running(&studio, cx), "the click on Run was swallowed");
}

#[gpui::test]
fn review5_run_shortcut_takes_the_composed_value(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::Vi, false, SIZES[1], "trim");
    let start = depth(&studio, cx);
    click_row(&studio, cx, 0);
    replace(cx, "Ti");
    input(&studio, cx).update_in(cx, |input, w, c| {
        input.replace_and_mark_text_in_range(None, "ếng", None, w, c)
    });
    keys(cx, "ctrl-f5");
    assert_eq!(typed(&studio, cx), json!("Tiếng"));
    assert_eq!(depth(&studio, cx), start + 1);
    assert!(running(&studio, cx));
}

#[gpui::test]
fn review5_run_shortcut_refuses_an_invalid_value(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "pad");
    let start = snapshot(&studio, cx);
    click_row(&studio, cx, 1);
    replace(cx, "12x");
    keys(cx, "ctrl-f5");
    assert!(!running(&studio, cx) && open_at(cx, 1));
    press(cx, "runtime-v1-run");
    assert!(!running(&studio, cx) && open_at(cx, 1));
    assert_eq!(snapshot(&studio, cx), start);
}

#[gpui::test]
fn review5_one_click_on_save_writes_the_value_on_screen(cx: &mut TestAppContext) {
    for click in [true, false] {
        let (studio, cx) = setup(cx);
        mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("review.lwflow");
        studio.update(cx, |s, c| {
            let draft = s.document.editable_mut().unwrap();
            draft.save_as(&path).unwrap();
            c.notify();
        });
        click_row(&studio, cx, 0);
        replace(cx, "saved text");
        if click {
            press(cx, "file.save");
        } else {
            keys(cx, "ctrl-s");
        }
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("saved text"), "click: {click}");
    }
}

#[gpui::test]
fn review5_one_click_on_another_step_commits_and_selects_it(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for view in ["alt-1", "alt-3"] {
        mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
        keys(cx, view);
        settle(cx);
        let start = depth(&studio, cx);
        click_row(&studio, cx, 0);
        replace(cx, "for trim");
        let card = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["node-not"].bounds.get()
        });
        cx.simulate_click(card.center(), Default::default());
        settle(cx);
        assert_eq!(typed(&studio, cx), json!("for trim"), "{view}");
        assert_eq!(depth(&studio, cx), start + 1, "{view}");
        assert_eq!(
            snapshot(&studio, cx).2,
            Some(Id::new("not").unwrap()),
            "{view}: the click selects the step"
        );
    }
}

#[gpui::test]
fn review5_one_click_below_an_open_choice_reaches_its_control(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "not");
    press(cx, "ea-support-disclosure");
    assert!(
        cx.debug_bounds("ea-support-action").is_some(),
        "control: one click opens the details"
    );
    press(cx, "ea-support-disclosure");
    assert!(cx.debug_bounds("ea-support-action").is_none());
    let shut = cx.debug_bounds("ea-support-disclosure").unwrap();
    click_row(&studio, cx, 0);
    let open = cx.debug_bounds("ea-support-disclosure").unwrap();
    assert!(!shut.contains(&open.center()), "the open choice moves it");
    press(cx, "ea-support-disclosure");
    assert!(
        cx.debug_bounds("ea-support-action").is_some(),
        "closing the choice moved the control from under the click"
    );
}

#[gpui::test]
fn review5_releasing_enter_does_not_reopen_the_field(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for (step, slot) in [("trim", 0), ("not", 0)] {
        mount(&studio, cx, Locale::En, false, SIZES[0], step);
        reach(&studio, cx, slot);
        for expect_open in [true, false] {
            let keystroke = gpui::Keystroke::parse("enter").unwrap();
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            settle(cx);
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
            settle(cx);
            assert_eq!(open_at(cx, slot), expect_open, "{step}");
        }
    }
}

/// Each control answers one click from a closed field, and the same click must
/// also work from an open one.
fn one_click(cx: &mut TestAppContext, selector: &'static str, done: fn(&Studio) -> bool) {
    for open in [false, true] {
        let (studio, cx) = setup(cx);
        mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
        if open {
            click_row(&studio, cx, 0);
            replace(cx, "typed");
        }
        press(cx, selector);
        settle(cx);
        if open {
            assert_eq!(typed(&studio, cx), json!("typed"));
        }
        assert!(
            studio.read_with(cx, |s, _| done(s)),
            "{selector}, field open: {open}"
        );
    }
}

#[gpui::test]
fn review5_one_click_on_the_view_menu_from_an_open_field(cx: &mut TestAppContext) {
    // Focus mode moved into this menu.
    one_click(cx, "file-trigger", |s| {
        s.menu == Some(super::super::Menu::File)
    });
}

#[gpui::test]
fn review5_one_click_on_check_from_an_open_field(cx: &mut TestAppContext) {
    one_click(cx, "draft.test", |s| s.test_panel.is_some());
}

#[gpui::test]
fn review5_one_click_on_the_file_menu_from_an_open_field(cx: &mut TestAppContext) {
    one_click(cx, "file-trigger", |s| s.menu.is_some());
}

fn one_click_adds(cx: &mut TestAppContext, library: bool) {
    for open in [false, true] {
        let (studio, cx) = setup(cx);
        mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
        if library {
            studio.update_in(cx, |s, w, c| {
                s.outline = false;
                w.focus(&s.library_search.focus_handle(c), c);
                c.notify();
            });
            settle(cx);
            cx.simulate_input("text.trim");
        }
        settle(cx);
        if open {
            click_row(&studio, cx, 0);
            replace(cx, "typed");
        }
        let at = if library {
            cx.debug_bounds("library-text.trim").unwrap().center()
        } else {
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                let key = draft.target_after_selection().key();
                s.canvas_controls.borrow()[&key].bounds.get().center()
            })
        };
        if library {
            library::double_click(cx, at);
        } else {
            cx.simulate_click(at, Default::default());
        }
        settle(cx);
        if open {
            assert_eq!(typed(&studio, cx), json!("typed"));
        }
        assert!(
            studio.read_with(cx, |s, _| s.picker.is_some()) && !open_at(cx, 0),
            "library: {library}, field open: {open}"
        );
    }
}

#[gpui::test]
fn review5_one_click_on_a_library_row_from_an_open_field(cx: &mut TestAppContext) {
    one_click_adds(cx, true);
}

#[gpui::test]
fn review5_one_click_on_a_gap_from_an_open_field(cx: &mut TestAppContext) {
    one_click_adds(cx, false);
}

#[gpui::test]
fn review5_a_loop_name_is_saved_once_by_a_press_elsewhere(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    let mut wire: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    wire["variables"] = json!([
        {"id":"parts","name":"Parts","scope":"local","type":"List"},
        {"id":"part","name":"Part","scope":"local","type":"Text"},
    ]);
    wire["body"] = json!([
        step(
            "split",
            "text.split",
            json!({"text": text("a,b"), "delimiter": text(",")}),
            json!({"parts":"parts"}),
        ),
        {"kind":"for_each","id":"each","items":"parts","item":"part","body":[]},
    ]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic workflow")
    };
    let mut draft = Draft::new(workflow);
    draft.selected = Some(Id::new("each").unwrap());
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        c.notify();
    });
    settle(cx);
    let start = snapshot(&studio, cx);
    let name = |cx: &mut VisualTestContext| {
        let wire: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
        wire["variables"][1]["name"].clone()
    };
    press(cx, "loop-item-name");
    // A name in use is refused and changes nothing.
    replace(cx, "Parts");
    keys(cx, "enter");
    assert_eq!(snapshot(&studio, cx), start);
    assert!(cx.debug_bounds("field-inline-error-1").is_some());
    replace(cx, "Piece");
    press(cx, "loop-items");
    settle(cx);
    assert_eq!(name(cx), json!("Piece"));
    assert_eq!(depth(&studio, cx), start.1 + 1);
    assert!(cx.debug_bounds("field-inline-0").is_some());
    keys(cx, "escape ctrl-z");
    assert_eq!(name(cx), json!("Part"));
    assert_eq!(depth(&studio, cx), start.1);
}

/// The painted reason lies inside what Properties shows.
fn reason_visible(cx: &mut VisualTestContext, slot: usize) -> bool {
    let clip = cx.debug_bounds("properties-scroll").unwrap();
    let reason = cx.debug_bounds(key("field-inline-error", slot)).unwrap();
    reason.top() >= clip.top() - px(1.) && reason.bottom() <= clip.bottom() + px(1.)
}

#[gpui::test]
fn review5_a_refused_value_shows_its_reason_where_it_opened(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for viewport in SIZES {
        for locale in [Locale::En, Locale::Vi] {
            mount(&studio, cx, locale, false, viewport, "pad");
            click_row(&studio, cx, 1);
            replace(cx, "12x");
            keys(cx, "enter");
            settle(cx);
            assert!(reason_visible(cx, 1), "{locale:?} {viewport:?}");
        }
    }
}

#[gpui::test]
fn review5_a_refused_save_brings_a_scrolled_field_back(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[2], "pad");
    click_row(&studio, cx, 1);
    replace(cx, "12x");
    keys(cx, "ctrl-s");
    settle(cx);
    assert!(reason_visible(cx, 1), "control: visible before scrolling");
    let clip = cx.debug_bounds("properties-scroll").unwrap();
    for distance in [-2000., 2000.] {
        cx.simulate_event(gpui::ScrollEvent {
            position: clip.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(distance))),
            ..Default::default()
        });
        settle(cx);
        keys(cx, "ctrl-s");
        settle(cx);
        assert!(reason_visible(cx, 1), "scrolled by {distance}");
    }
}

#[gpui::test]
fn review5_closing_the_window_with_an_invalid_value_asks(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "pad");
    click_row(&studio, cx, 1);
    replace(cx, "12x");
    assert!(!studio.update_in(cx, |s, w, c| s.should_close(w, c)));
    assert!(
        cx.has_pending_prompt(),
        "the user can still discard and close"
    );
}

#[gpui::test]
fn review5_another_window_in_front_keeps_the_field_and_its_text(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    let start = snapshot(&studio, cx);
    click_row(&studio, cx, 0);
    replace(cx, "half typed");
    cx.deactivate_window();
    settle(cx);
    assert_eq!(snapshot(&studio, cx), start);
    cx.update(|w, _| w.activate_window());
    settle(cx);
    assert!(open_at(cx, 0));
    cx.simulate_input("!");
    keys(cx, "enter");
    assert_eq!(typed(&studio, cx), json!("half typed!"));
    assert_eq!(depth(&studio, cx), start.1 + 1);
}

#[gpui::test]
fn review5_focus_mode_and_view_changes_commit_once(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for shortcut in ["ctrl-alt-f", "ctrl-alt-b", "ctrl-b", "alt-3", "alt-2"] {
        mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
        let start = depth(&studio, cx);
        click_row(&studio, cx, 0);
        replace(cx, "kept");
        keys(cx, shortcut);
        settle(cx);
        assert!(closed(&studio, cx), "{shortcut}");
        assert_eq!(typed(&studio, cx), json!("kept"), "{shortcut}");
        assert_eq!(depth(&studio, cx), start + 1, "{shortcut}");
        if shortcut == "ctrl-alt-f" {
            keys(cx, shortcut);
        }
    }
}

/// The runtime refuses this exact step whatever file or input it is given.
#[gpui::test]
fn review5_a_step_the_runtime_always_refuses_is_not_said_to_run(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    let mut wire: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    wire["variables"] = json!([{"id":"day","name":"Day","scope":"output","type":"Date"}]);
    wire["body"] = json!([step(
        "parse",
        "date.parse",
        json!({"text": text("2024-02-29"), "format": text("yyyy-MM-dd"), "timezone": text("UTC")}),
        json!({"date":"day"}),
    )]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic workflow")
    };
    let mut draft = Draft::new(workflow);
    draft.selected = Some(Id::new("parse").unwrap());
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        c.notify();
    });
    settle(cx);
    let tree = nodes(cx);
    let promised = named(&tree, "Label", "Runs in this version");
    keys(cx, "ctrl-f5");
    for _ in 0..40 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        settle(cx);
        if cx.debug_bounds("run-results-reading").is_some() {
            break;
        }
    }
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    assert!(
        tree.contains("Clear Timezone in the rejected step."),
        "control: the runtime refuses it"
    );
    assert_eq!(promised, 0, "Properties promised that this step runs");
}

#[gpui::test]
fn review5_deleting_the_edited_step_keeps_the_edit_under_undo(cx: &mut TestAppContext) {
    use crate::studio::palette::Command;
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    let start = snapshot(&studio, cx);
    click_row(&studio, cx, 0);
    replace(cx, "before delete");
    studio.update_in(cx, |s, w, c| s.execute(Command::Delete, w, c));
    settle(cx);
    assert!(closed(&studio, cx));
    assert_eq!(depth(&studio, cx), start.1 + 2);
    keys(cx, "ctrl-z");
    assert_eq!(typed(&studio, cx), json!("before delete"));
    keys(cx, "ctrl-z");
    assert_eq!(typed(&studio, cx), json!("old"));
    assert_eq!(depth(&studio, cx), start.1);
}

#[gpui::test]
fn review5_a_change_on_disk_never_drops_the_open_field(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("review.lwflow");
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.save_as(&path).unwrap();
        c.notify();
    });
    let theirs = std::fs::read_to_string(&path)
        .unwrap()
        .replace("old", "theirs");
    click_row(&studio, cx, 0);
    replace(cx, "mine");
    cx.deactivate_window();
    settle(cx);
    std::fs::write(&path, &theirs).unwrap();
    cx.update(|w, _| w.activate_window());
    settle(cx);
    assert!(open_at(cx, 0), "looking at the disk leaves the field alone");
    keys(cx, "enter");
    assert_eq!(typed(&studio, cx), json!("mine"));
    keys(cx, "ctrl-s");
    settle(cx);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        theirs,
        "Save does not overwrite the other version"
    );
    // The field is open again when Reload is pressed: it asks before discarding.
    click_row(&studio, cx, 0);
    replace(cx, "mine too");
    press(cx, "disk-conflict-reload");
    assert_eq!(typed(&studio, cx), json!("mine too"));
    assert!(cx.has_pending_prompt());
}
