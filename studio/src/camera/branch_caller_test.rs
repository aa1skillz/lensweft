use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

#[gpui::test]
fn exact_branch_return_retains_visible_child_and_stock_first_child_navigation(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |value: &str| Id::new(value).unwrap();
    let action = |value: &str| Node::Action {
        id: id(value),
        action: Action::Log {
            message: "Identical text, different authored identity".into(),
        },
    };
    let workflow = WorkflowDocument::new(
        id("exact-branch-caller"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: true,
            then_body: vec![Node::If {
                id: id("inner"),
                condition: false,
                then_body: vec![action("first-step"), action("actual-origin")],
                else_body: vec![action("opposite-arm")],
            }],
            else_body: vec![action("other-branch")],
        }],
    )
    .unwrap();

    for (locale, width, height, view_key, target_view) in [
        (Locale::Vi, 352., 320., "alt-3", View::Steps),
        (Locale::En, 1500., 800., "alt-1", View::Flowchart),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            let draft = Draft::new(WorkflowDraft::new(
                "Exact nested branch",
                EditorSession::new(workflow.clone()),
            ));
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_accessibility_activation();
        test.simulate_keystrokes(&format!("alt-1 {view_key} home right right down"));
        draw(test);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                d.editor().undo_depth(),
                d.is_dirty(),
            )
        };
        let before = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(d.view == target_view);
            assert_eq!(d.selected.as_ref(), Some(&id("actual-origin")));
            assert!(
                s.canvas_controls.borrow()["node-actual-origin"]
                    .focus
                    .is_focused(w)
            );
            snapshot(s)
        });
        if locale == Locale::Vi {
            // Compact keyboard parent route, using the same workflow scene.
            test.simulate_keystrokes("left");
        } else {
            // Real existing wide pointer control, not a model-only dispatch.
            let button = test.debug_bounds("view.flow-parent-if").unwrap();
            test.simulate_click(button.center(), Default::default());
        }
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let proof = s.current_branch_caller().unwrap();
            assert_eq!(proof.scope.len(), 2);
            assert_eq!(proof.child.as_str(), "actual-origin");
            assert_eq!(proof.parent.as_str(), "inner");
            assert!(s.canvas_controls.borrow()["node-inner"].focus.is_focused(w));
            assert_eq!(snapshot(s), before);
        });
        if locale == Locale::Vi {
            test.simulate_keystrokes("alt-right");
        } else {
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("Return to previous branch step");
            test.simulate_keystrokes("enter");
        }
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let target = &s.canvas_controls.borrow()["node-actual-origin"];
            assert_eq!(
                s.document.editable().unwrap().selected.as_ref(),
                Some(&id("actual-origin"))
            );
            assert!(target.focus.is_focused(w) && target.focus.is_rendered(w));
            assert!(s.scroll.bounds().contains(&target.bounds.get().center()));
            assert!(s.current_branch_caller().is_none());
            assert_eq!(snapshot(s), before);
        });

        // An ordinary Right still chooses the first authored child and retires
        // the other route. Alt+Right must not bounce to the previous sibling.
        test.simulate_keystrokes("left right alt-right");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.current_branch_caller().is_none());
            assert_eq!(
                s.document.editable().unwrap().selected.as_ref(),
                Some(&id("first-step"))
            );
            assert!(
                s.canvas_controls.borrow()["node-first-step"]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(snapshot(s), before);
        });
    }
}

fn nested_return_scene<'a>(
    cx: &'a mut TestAppContext,
    locale: Locale,
    width: f32,
    height: f32,
    view_key: &str,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let id = |value: &str| Id::new(value).unwrap();
    let action = |value: &str| Node::Action {
        id: id(value),
        action: Action::Log {
            message: "The same authored label".into(),
        },
    };
    let workflow = WorkflowDocument::new(
        id("nested-controlling-if-return"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: true,
            then_body: vec![Node::If {
                id: id("inner"),
                condition: false,
                then_body: vec![action("then-head")],
                else_body: vec![action("else-head"), action("true-origin")],
            }],
            else_body: vec![action("other-arm")],
        }],
    )
    .unwrap();
    let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(width), px(height)));
    studio.update_in(test, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        let draft = Draft::new(WorkflowDraft::new(
            "Nested controlling If",
            EditorSession::new(workflow),
        ));
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
        w.activate_window();
    });
    test.simulate_keystrokes(&format!("alt-1 {view_key} home right right down down"));
    draw(test);
    (studio, test)
}

fn assert_visible_exact(studio: &Entity<Studio>, test: &mut VisualTestContext, id: &str) {
    test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        let controls = s.canvas_controls.borrow();
        let card = &controls[&format!("node-{id}")];
        assert_eq!(d.selected.as_ref().unwrap().as_str(), id);
        assert!(
            card.focus.is_focused(w) && card.focus.is_rendered(w),
            "{id}"
        );
        assert!(
            s.scroll.bounds().contains(&card.bounds.get().center()),
            "{id}"
        );
    });
}

#[gpui::test]
fn nested_controlling_if_return_unwinds_to_the_same_nonfirst_else_step(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height, view_key) in [
        (Locale::Vi, 352., 320., "alt-3"),
        (Locale::En, 1500., 800., "alt-1"),
    ] {
        let (studio, test) = nested_return_scene(cx, locale, width, height, view_key);
        assert_visible_exact(&studio, test, "true-origin");
        let (wire, history, dirty, camera) = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                d.is_dirty(),
                s.camera,
            )
        });

        // Exercise the supported pointer affordance and physical keys in
        // their actual views; neither evaluates the If conditions.
        if locale == Locale::En {
            let trigger = test.debug_bounds("view.flow-parent-if").unwrap();
            test.simulate_click(trigger.center(), Default::default());
        } else {
            test.simulate_keystrokes("left");
        }
        draw(test);
        assert_visible_exact(&studio, test, "inner");
        // In Steps the first Left puts the steps of the inner If away.
        test.simulate_keystrokes(if view_key == "alt-3" {
            "left left"
        } else {
            "left"
        });
        draw(test);
        assert_visible_exact(&studio, test, "outer");

        if locale == Locale::En {
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("Return to previous branch step");
            test.simulate_keystrokes("enter");
        } else {
            test.simulate_keystrokes("alt-right");
        }
        draw(test);
        assert_visible_exact(&studio, test, "inner");
        test.simulate_keystrokes("alt-right");
        draw(test);
        if view_key == "alt-3" {
            // The inner If was folded. Its row takes the keyboard a frame later.
            for _ in 0..2 {
                test.update(|w, c| w.simulate_next_frame(c));
                draw(test);
            }
        }
        assert_visible_exact(&studio, test, "true-origin");
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.current_branch_caller().is_none());
            assert!(s.camera == camera);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
            assert_eq!(d.is_dirty(), dirty);
        });
    }
}

#[gpui::test]
fn changing_branch_navigation_retires_nested_return_instead_of_retargeting(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = nested_return_scene(cx, Locale::Vi, 352., 320., "alt-3");
    assert_visible_exact(&studio, test, "true-origin");
    let before = studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        (d.portable_test_wire().unwrap(), d.editor().history_state())
    });
    // The second Left puts the steps of the inner If away.
    test.simulate_keystrokes("left left left alt-right");
    draw(test);
    assert_visible_exact(&studio, test, "inner");
    // A direct visit to the first Then child replaces the old stack. The
    // next Alt+Right must not jump into the original Else.
    test.simulate_keystrokes("right right alt-right");
    draw(test);
    assert_visible_exact(&studio, test, "then-head");
    studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(s.current_branch_caller().is_none());
        assert_eq!(
            (d.portable_test_wire().unwrap(), d.editor().history_state()),
            before
        );
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn nested_flowchart_return_survives_physical_wheel_zoom(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::En, 1500., 800.), (Locale::Vi, 352., 320.)] {
        let (studio, test) = nested_return_scene(cx, locale, width, height, "alt-1");
        assert_visible_exact(&studio, test, "true-origin");
        let (wire, history, dirty) = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == Camera::Actual);
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                d.is_dirty(),
            )
        });
        test.simulate_keystrokes("left left");
        draw(test);
        assert_visible_exact(&studio, test, "outer");
        let cursor = studio.read_with(test, |s, _| s.flow_bounds().unwrap().center());
        test.simulate_event(gpui::ScrollEvent {
            position: cursor,
            modifiers: gpui::Modifiers::control(),
            delta: gpui::ScrollDelta::Lines(point(0., 1.)),
            ..Default::default()
        });
        draw(test);
        let zoomed = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "outer");
            assert!(s.canvas_controls.borrow()["node-outer"].focus.is_focused(w));
            assert!(
                matches!(s.camera, Camera::Manual(z) if (z - 1.1).abs() < 0.001),
                "{locale:?}: physical wheel must change the real Camera before Return"
            );
            s.camera
        });

        test.simulate_keystrokes("alt-right");
        draw(test);
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(
                d.selected.as_ref().unwrap().as_str(),
                "inner",
                "{locale:?}: physical wheel zoom must not erase the first authored Return"
            );
        });
        assert_visible_exact(&studio, test, "inner");
        test.simulate_keystrokes("alt-right");
        draw(test);
        assert_visible_exact(&studio, test, "true-origin");
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == zoomed);
            assert!(s.current_branch_caller().is_none());
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
            assert_eq!(d.is_dirty(), dirty);
        });
    }
}

#[gpui::test]
fn exact_flowchart_return_survives_reset_but_not_a_new_branch_choice(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = nested_return_scene(cx, Locale::En, 1500., 800., "alt-1");
    assert_visible_exact(&studio, test, "true-origin");
    let (cursor, wire, history) = studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        (
            s.flow_bounds().unwrap().center(),
            d.portable_test_wire().unwrap(),
            d.editor().history_state(),
        )
    });
    test.simulate_event(gpui::ScrollEvent {
        position: cursor,
        modifiers: gpui::Modifiers::control(),
        delta: gpui::ScrollDelta::Lines(point(0., 1.)),
        ..Default::default()
    });
    draw(test);
    studio.read_with(test, |s, _| assert!(matches!(s.camera, Camera::Manual(_))));
    test.simulate_keystrokes("left left");
    draw(test);
    assert_visible_exact(&studio, test, "outer");
    test.simulate_keystrokes("ctrl-0");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(s.camera == Camera::Actual);
        assert_eq!(s.scroll.offset(), Point::default());
        assert!(s.canvas_controls.borrow()["node-outer"].focus.is_focused(w));
    });
    test.simulate_keystrokes("alt-right");
    draw(test);
    studio.read_with(test, |s, _| {
        assert_eq!(
            s.document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str(),
            "inner",
            "physical 1:1 reset must not erase the first authored Return"
        );
    });
    assert_visible_exact(&studio, test, "inner");
    // A user choosing a different authored row still supersedes Return.
    test.simulate_keystrokes("right right alt-right");
    draw(test);
    assert_visible_exact(&studio, test, "then-head");
    studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(s.camera == Camera::Actual);
        assert!(s.current_branch_caller().is_none());
        assert_eq!(d.portable_test_wire().unwrap(), wire);
        assert_eq!(d.editor().history_state(), history);
        assert_eq!(d.editor().undo_depth(), 0);
    });
}
