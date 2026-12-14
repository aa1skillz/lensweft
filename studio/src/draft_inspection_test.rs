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
        press(cx, "f5");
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
    press(cx, "f5");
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

    press(cx, "f5");
    studio.read_with(cx, |s, _| {
        let panel = s.test_panel.as_ref().unwrap();
        let State::Blocked(problems) = &panel.state else {
            panic!()
        };
        assert_eq!(panel.rows(), 3);
        assert_eq!(
            context(&problems[0].location, Locale::En),
            "Inactive · If outer / Then"
        );
        assert_eq!(
            context(&problems[1].location, Locale::En),
            "On path · If inner / Then"
        );
        assert_eq!(context(&problems[2].location, Locale::Vi), "Luồng chính");
        assert_eq!(problem_summary(problems, Locale::En), "Problems · 3");
    });
    press(cx, "left");
    assert_selection(cx, "outer");

    // Reverse tab from the primary control and activate the If shortcut.
    for key in ["f5", "down", "shift-tab", "enter"] {
        press(cx, key);
    }
    assert_selection(cx, "inner");

    // Main has no parent: no stale shortcut, and Enter still reveals the blocker.
    for key in ["f5", "end", "left"] {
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
        press(cx, "f5");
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
