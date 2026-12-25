use super::*;
use gpui::{TestAppContext, VisualTestContext};
use std::fs;

fn press(cx: &mut VisualTestContext, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
}

#[gpui::test]
fn blank_log_opens_properties_then_repairs_in_one_edit(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("repair-log.lwflow");
    let bytes = include_bytes!("../samples/repair-log.lwflow");
    fs::write(&path, bytes).unwrap();
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    for (locale, finish) in [(Locale::En, "escape"), (Locale::Vi, "enter")] {
        studio.update(cx, |s, _| s.locale = locale);
        press(cx, "ctrl-alt-f5");
        studio.read_with(cx, |s, _| {
            let panel = s.test_panel.as_ref().unwrap();
            assert!(matches!(
                panel.selected_problem().unwrap().location,
                Location::Inactive(_)
            ));
        });
        press(cx, "enter");
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.test_panel.is_none() && s.picker.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "repair");
            let input = &s.property.as_ref().unwrap().input;
            assert!(input.focus_handle(app).is_focused(w));
            assert_eq!(input.read(app).value(), " \u{a0}\u{3000}");
            assert!(s.show_panel(super::super::Panel::Properties, w));
        });
        press(cx, "enter");
        cx.update(|w, app| {
            let edit = studio.read(app).property.as_ref().unwrap();
            assert!(edit.error.is_some() && edit.input.focus_handle(app).is_focused(w));
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("đã sửa");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document(), &before);
            assert!(!draft.editor().can_undo() && !draft.is_dirty());
        });
        press(cx, finish);
        studio.read_with(cx, |s, _| {
            assert!(s.property.is_none() && s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            if finish == "escape" {
                assert_eq!(draft.document(), &before);
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            } else {
                assert_eq!(draft.message_target().unwrap().1, "đã sửa");
                assert_eq!(draft.document().revision(), before.revision() + 1);
                assert_eq!(draft.editor().undo_depth(), 1);
                assert!(draft.is_dirty());
            }
        });
    }
    press(cx, "ctrl-alt-f5");
    assert!(studio.read_with(cx, |s, _| matches!(
        s.test_panel.as_ref().unwrap().state,
        State::Ready(_)
    )));
    press(cx, "enter");
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_millis(310));
        cx.run_until_parked();
    }
    studio.read_with(cx, |s, _| {
        let State::Started { test, .. } = &s.test_panel.as_ref().unwrap().state else {
            panic!("expected a simulation")
        };
        assert_eq!(test.status(), Status::Complete);
        assert_eq!(test.results().len(), 2);
        assert_eq!(test.results()[1].id.as_str(), "masked");
        assert_eq!(test.results()[1].outcome, Outcome::Message(None));
    });
    press(cx, "end");
    press(cx, "enter");
    studio.read_with(cx, |s, _| {
        assert!(s.property.is_none() && s.test_panel.is_none());
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "masked");
    });
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().body(), before.body());
        assert_eq!(draft.document().revision(), before.revision() + 2);
        assert!(!draft.editor().can_undo() && !draft.is_dirty());
    });
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[gpui::test]
fn stale_log_problem_cannot_select_or_edit_another_draft(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("repair-log.lwflow");
    let bytes = include_bytes!("../samples/repair-log.lwflow");
    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    for (key, changed) in [
        ("revision", serde_json::json!(2)),
        ("workflow_id", serde_json::json!("other")),
    ] {
        fs::write(&path, bytes).unwrap();
        cx.simulate_keystrokes("ctrl-o");
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        press(cx, "ctrl-alt-f5");
        let mut replacement: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        replacement[key] = changed;
        fs::write(&path, serde_json::to_vec(&replacement).unwrap()).unwrap();
        let expected = studio.update(cx, |s, cx| {
            assert!(matches!(
                s.test_panel
                    .as_ref()
                    .unwrap()
                    .selected_problem()
                    .map(|p| &p.problem),
                Some(Problem::Blank(id)) if id.as_str() == "repair"
            ));
            s.document = Document::open(path.clone()).unwrap();
            cx.notify();
            s.document.editable().unwrap().workflow_bytes()
        });
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
        });
        assert!(cx.debug_bounds("test-stale-check").is_some());
        assert!(cx.debug_bounds("test-action").is_none());

        let assert_unchanged = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), expected);
            assert!(draft.selected.is_none() && !draft.editor().can_undo() && !draft.is_dirty());
        };
        press(cx, "enter");
        studio.read_with(cx, |s, _| {
            assert!(s.property.is_none() && s.test_panel.is_some());
            assert_unchanged(s);
        });

        press(cx, "escape");
        studio.read_with(cx, |s, _| {
            assert!(s.property.is_none() && s.test_panel.is_none());
            assert_unchanged(s);
        });
    }
}

#[gpui::test]
fn help_returns_to_the_same_text_field_on_an_inactive_branch(cx: &mut TestAppContext) {
    use lensweft_editor::TextField;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("repair.lwflow");
    let bytes = include_bytes!("../samples/repair-text.lwflow");
    fs::write(&path, bytes).unwrap();
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-3");
    for (locale, field, hint) in [
        (Locale::En, TextField::Source, "source text"),
        (Locale::Vi, TextField::Find, "một dấu cách"),
    ] {
        let before = studio.update(cx, |s, _| {
            s.locale = locale;
            s.document.editable().unwrap().workflow_bytes()
        });
        press(cx, "ctrl-alt-f5");
        if field == TextField::Find {
            press(cx, "down");
        }
        press(cx, "f1");
        studio.read_with(cx, |s, _| {
            let panel = s.test_panel.as_ref().unwrap();
            let guide = panel.guide.as_ref().unwrap();
            assert!(guide.items().next().unwrap().contains(hint));
            assert!(matches!(
                panel.selected_problem().unwrap().location,
                Location::Inactive(_)
            ));
        });
        for key in ["end", "escape"] {
            press(cx, key);
        }
        cx.update(|w, app| {
            let panel = studio.read(app).test_panel.as_ref().unwrap();
            assert!(panel.guide.is_none() && panel.primary.is_focused(w));
            assert!(matches!(&panel.selected_problem().unwrap().problem,
                Problem::BlankInput(id, f) if id.as_str() == "clean_label" && *f == field));
        });
        press(cx, "enter");
        cx.run_until_parked();
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.test_panel.is_none());
            assert!(
                s.picker
                    .as_ref()
                    .unwrap()
                    .phase
                    .focus_handle(app)
                    .is_focused(w)
            );
        });
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(file_form::required(field, locale))
            );
        });
        cx.simulate_keystrokes("escape");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "clean_label");
            assert_eq!(d.workflow_bytes(), before);
            assert!(!d.editor().can_undo() && !d.is_dirty());
        });
    }
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[gpui::test]
fn help_follows_the_selected_problem_without_touching_the_draft(cx: &mut TestAppContext) {
    use serde_json::{Value, json};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocked.lwflow");
    let mut fixture: Value =
        serde_json::from_str(include_str!("../samples/read-csv.lwflow")).unwrap();
    let body = fixture["body"].as_array_mut().unwrap();
    for index in 1..8 {
        let mut csv = body[0].clone();
        csv["id"] = json!(format!("read_{index}"));
        body.push(csv);
    }
    let log = |id, message| {
        json!({
            "kind": "action", "id": id, "action": "system.log", "version": 1,
            "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": message}}},
            "outputs": {}
        })
    };
    body.push(json!({
        "kind": "if", "id": "decision",
        "condition": {"kind": "literal", "value": {"type": "Boolean", "value": false}},
        "then": [log("repair", "   ")],
        "else": [log("masked", "**private literal**")]
    }));
    let bytes = serde_json::to_vec_pretty(&fixture).unwrap();
    fs::write(&path, &bytes).unwrap();

    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    let history = studio.update(cx, |s, _| {
        s.locale = Locale::Vi;
        s.document.editable().unwrap().editor().history_state()
    });
    press(cx, "ctrl-alt-f5");
    press(cx, "end");
    let offset = studio.read_with(cx, |s, _| s.test_panel.as_ref().unwrap().scroll.offset());
    assert!(offset.y < px(0.));
    press(cx, "f1");
    cx.update(|w, c| {
        let panel = studio.read(c).test_panel.as_ref().unwrap();
        assert!(panel.primary.is_focused(w));
        let guide = panel.guide.as_ref().unwrap();
        assert_eq!(guide.heading, "Gợi ý · repair");
        let text = guide.items().collect::<Vec<_>>().join("\n");
        assert!(text.contains("khoảng trắng"));
        assert!(text.contains("Nhánh không được chọn"));
        assert!(!text.contains("**") && !text.contains("private literal"));
        assert!(guide.scroll.bounds().size.height > px(0.));
    });
    press(cx, "end");
    studio.read_with(cx, |s, _| {
        let panel = s.test_panel.as_ref().unwrap();
        let scroll = &panel.guide.as_ref().unwrap().scroll;
        assert!(scroll.offset().y < px(0.));
        assert_eq!(scroll.offset().y, -scroll.max_offset().y);
    });
    press(cx, "home");
    press(cx, "escape");
    cx.update(|w, c| {
        let panel = studio.read(c).test_panel.as_ref().unwrap();
        assert!(panel.primary.is_focused(w) && panel.guide.is_none());
        assert_eq!(panel.selected, Some(8));
        assert_eq!(panel.scroll.offset(), offset);
    });

    #[cfg(debug_assertions)]
    {
        let toggle = cx.debug_bounds("test-help").unwrap();
        assert!(toggle.right() <= px(352.) && toggle.left() >= px(0.));
        cx.simulate_click(toggle.center(), Default::default());
        cx.run_until_parked();
        let guide = cx.debug_bounds("test-help-body").unwrap();
        let show = cx.debug_bounds("test-action").unwrap();
        let fix = cx.debug_bounds("test-help-item-0").unwrap();
        assert!(fix.top() == guide.top() && fix.right() <= guide.right());
        assert!(cx.debug_bounds("test-help-item-2").is_some());
        assert!(cx.debug_bounds("test-results").is_none());
        assert!(toggle.bottom() <= guide.top() && guide.bottom() <= show.top());
        assert!(show.right() <= px(352.) && show.bottom() <= px(320.));
    }
    #[cfg(not(debug_assertions))]
    press(cx, "f1");
    press(cx, "left");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "decision");
    });
    studio.update(cx, |s, _| s.locale = Locale::En);
    for key in ["ctrl-alt-f5", "down", "tab", "tab", "enter"] {
        press(cx, key);
    }
    cx.update(|w, c| {
        let panel = studio.read(c).test_panel.as_ref().unwrap();
        assert!(panel.help.is_focused(w));
        let guide = panel.guide.as_ref().unwrap();
        let text = guide.items().collect::<Vec<_>>().join("\n");
        assert!(text.contains("Read CSV") && text.contains("no access"));
        assert!(!text.contains("← If") && !text.contains("read_1"));
    });
    press(cx, "tab");
    press(cx, "enter");
    studio.read_with(cx, |s, _| {
        assert!(s.test_panel.is_none());
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "read_1");
        assert_eq!(draft.editor().history_state(), history);
        assert!(!draft.is_dirty() && !draft.editor().can_undo());
    });
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[gpui::test]
fn help_for_an_empty_draft_has_no_navigation_target(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.lwflow");
    let mut fixture: serde_json::Value =
        serde_json::from_str(include_str!("../samples/read-csv.lwflow")).unwrap();
    fixture["body"] = serde_json::json!([]);
    fs::write(&path, serde_json::to_vec(&fixture).unwrap()).unwrap();
    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    cx.run_until_parked();
    for key in ["ctrl-alt-f5", "f1", "left", "down"] {
        press(cx, key);
    }
    studio.read_with(cx, |s, _| {
        let panel = s.test_panel.as_ref().unwrap();
        let guide = panel.guide.as_ref().unwrap();
        assert!(guide.items().next().unwrap().contains("Add a Log"));
        assert!(panel.target(s.locale).is_none() && panel.rows() == 0);
    });
    press(cx, "f1");
    press(cx, "enter");
    studio.read_with(cx, |s, _| {
        assert!(s.test_panel.is_none());
        let draft = s.document.editable().unwrap();
        assert!(draft.selected.is_none() && !draft.is_dirty() && !draft.editor().can_undo());
    });
}

#[gpui::test]
fn draft_inspection_keyboard_reveals_second_blocker_without_editing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("read-csv.lwflow");
    let mut fixture: serde_json::Value =
        serde_json::from_str(include_str!("../samples/read-csv.lwflow")).unwrap();
    let body = fixture["body"].as_array_mut().unwrap();
    for id in ["read_second", "read_last"] {
        let mut step = body[0].clone();
        step["id"] = serde_json::json!(id);
        body.push(step);
    }
    let bytes = serde_json::to_vec_pretty(&fixture).unwrap();
    fs::write(&path, &bytes).unwrap();

    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-3");
    let (document, selection, history) = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.view == View::Steps);
        assert_eq!(draft.document().body().len(), 3);
        assert!(!draft.is_dirty() && !draft.editor().can_undo());
        (
            draft.document().clone(),
            draft.selected.clone(),
            draft.editor().history_state(),
        )
    });

    let second = Id::new("read_second").unwrap();
    for (key, expected_selection) in [("escape", selection.as_ref()), ("enter", Some(&second))] {
        press(cx, "ctrl-alt-f5");
        assert!(studio.read_with(cx, |s, _| s.test_panel.is_some()));
        press(cx, "down");
        press(cx, key);

        assert!(!cx.did_prompt_for_paths());
        assert!(!cx.did_prompt_for_new_path());
        assert!(!cx.has_pending_prompt());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        studio.read_with(cx, |s, _| {
            assert!(s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert!(draft.view == View::Steps);
            assert_eq!(draft.document(), &document);
            assert_eq!(draft.editor().history_state(), history);
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
            assert_eq!(
                draft.selected.as_ref(),
                expected_selection,
                "selection after F5, Down and {key}"
            );
        });
    }
}

#[cfg(any(target_os = "linux", windows))]
#[gpui::test]
fn stopped_trace_keeps_home_visible_across_pending_tick(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trace.lwflow");
    let mut fixture: serde_json::Value =
        serde_json::from_slice(&Draft::sample().workflow_bytes()).unwrap();
    let body = fixture["body"].as_array_mut().unwrap();
    for i in 0..9 {
        let mut step = body[0].clone();
        step["id"] = serde_json::json!(format!("step_{i}"));
        body.push(step);
    }
    fs::write(&path, serde_json::to_vec(&fixture).unwrap()).unwrap();

    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    press(cx, "ctrl-alt-f5");
    press(cx, "enter");
    for _ in 0..8 {
        cx.executor().advance_clock(Duration::from_millis(310));
        cx.run_until_parked();
    }
    press(cx, "escape");
    let offset = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let panel = s.test_panel.as_ref().unwrap();
            assert_eq!(panel.rows(), 8);
            panel.scroll.offset().y
        })
    };
    assert!(offset(cx) < px(0.));
    press(cx, "home");
    assert_eq!(offset(cx), px(0.));
    cx.executor().advance_clock(Duration::from_millis(310));
    cx.run_until_parked();
    assert_eq!(offset(cx), px(0.), "tick after Stop moved the selected row");
    press(cx, "enter");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "intake");
        assert!(!draft.is_dirty() && !draft.editor().can_undo());
    });
}

#[gpui::test]
fn blocked_draft_distinguishes_skipped_arm_and_jumps_to_the_correct_if(cx: &mut TestAppContext) {
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested.lwflow");
    let mut fixture: Value =
        serde_json::from_str(include_str!("../samples/read-csv.lwflow")).unwrap();
    let csv = |name| {
        let mut step = fixture["body"][0].clone();
        step["id"] = json!(name);
        step
    };
    let branch = |name, flag, yes: Value, no: Value| {
        json!({
            "id": name, "kind": "if",
            "condition": {"kind": "literal", "value": {"type": "Boolean", "value": flag}},
            "then": yes, "else": no
        })
    };
    fixture["body"] = json!([
        branch(
            "outer",
            false,
            json!([branch("bypassed", true, json!([csv("a")]), json!([]))]),
            json!([branch("inner", true, json!([csv("b")]), json!([]))])
        ),
        csv("tail")
    ]);
    let bytes = serde_json::to_vec_pretty(&fixture).unwrap();
    fs::write(&path, &bytes).unwrap();

    cx.update(bind_keys);
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-3");
    let (before, history) = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (draft.document().clone(), draft.editor().history_state())
    });
    let assert_selection = |cx: &mut VisualTestContext, expected: &str| {
        assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        studio.read_with(cx, |s, _| {
            assert!(s.test_panel.is_none());
            let draft = s.document.editable().unwrap();
            assert!(draft.view == View::Steps);
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), expected);
            assert_eq!(draft.document(), &before);
            assert_eq!(draft.editor().history_state(), history);
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
    };

    press(cx, "ctrl-alt-f5");
    studio.read_with(cx, |s, _| {
        let panel = s.test_panel.as_ref().unwrap();
        let State::Blocked(problems) = &panel.state else {
            panic!()
        };
        assert_eq!(panel.rows(), 3);
        assert_eq!(
            context(&problems[0].location, Locale::En),
            "Inactive · If outer / Yes"
        );
        assert_eq!(
            context(&problems[1].location, Locale::En),
            "On path · If inner / Yes"
        );
        assert_eq!(context(&problems[2].location, Locale::Vi), "Luồng chính");
        assert_eq!(problem_summary(problems, Locale::En), "Problems · 3");
    });
    press(cx, "left");
    assert_selection(cx, "outer");

    // Reverse tab from the primary control and activate the If shortcut.
    for key in ["ctrl-alt-f5", "down", "shift-tab", "enter"] {
        press(cx, key);
    }
    assert_selection(cx, "inner");

    // Main has no parent: no stale shortcut, and Enter still reveals the blocker.
    for key in ["ctrl-alt-f5", "end", "left"] {
        press(cx, key);
    }
    studio.read_with(cx, |s, _| {
        assert!(s.test_panel.as_ref().unwrap().controlling_if().is_none());
    });
    press(cx, "enter");
    assert_selection(cx, "tail");

    #[cfg(debug_assertions)]
    {
        studio.update(cx, |s, _| s.locale = Locale::Vi);
        cx.simulate_resize(size(px(352.), px(320.)));
        press(cx, "ctrl-alt-f5");
        let button = cx.debug_bounds("test-condition").unwrap();
        let action = cx.debug_bounds("test-action").unwrap();
        assert!(button.left() >= px(0.) && button.right() <= action.left());
        assert!(action.right() <= px(352.) && action.bottom() <= px(320.));
        cx.simulate_click(button.center(), Default::default());
        cx.run_until_parked();
        assert_selection(cx, "outer");
    }
}

#[test]
fn limit_blockers_do_not_claim_a_complete_count() {
    for problem in [
        Problem::TooManyNodes(Id::new("excess").unwrap()),
        Problem::TooMuchText(Id::new("long").unwrap()),
    ] {
        let issues = [Diagnostic {
            problem,
            location: Location::Main,
        }];
        assert_eq!(
            problem_summary(&issues, Locale::En),
            "Check incomplete · Problems · 1"
        );
        assert_eq!(
            problem_summary(&issues, Locale::Vi),
            "Kiểm tra chưa hết · Vấn đề · 1"
        );
    }
}
