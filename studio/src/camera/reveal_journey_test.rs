use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

fn paint(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.simulate_next_frame(c);
        w.draw(c).clear(c);
    });
}

fn builder() -> WorkflowDocument {
    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }
    let action = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Same label, different authored step".into(),
        },
    };
    WorkflowDocument::new(
        id("designer-reveal-round-trip"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: true,
            then_body: vec![Node::If {
                id: id("inner"),
                condition: true,
                then_body: (0..32)
                    .map(|i| action(&format!("prefix-{i:02}")))
                    .chain(std::iter::once(action("reveal-existing-row")))
                    .collect(),
                else_body: vec![action("sibling-arm")],
            }],
            else_body: vec![action("another-branch")],
        }],
    )
    .unwrap()
}

#[gpui::test]
fn explicit_reveal_carries_the_same_nested_selection_round_trip_and_retires_manual_pan(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let doc = builder();
    let id = Id::new("reveal-existing-row").unwrap();
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 768.)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "One exact nested selection",
                EditorSession::new(doc.clone()),
            ));
            draft.selected = Some(id.clone());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.choices.one_line = true;
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_keystrokes("alt-1 f");
        paint(test);
        let reveal = |test: &mut VisualTestContext| {
            studio.update_in(test, |s, w, c| w.focus(&s.layout_trigger, c));
            test.simulate_keystrokes(
                "down home down down down down down down down down down enter",
            );
            paint(test);
        };
        reveal(test);

        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.selected.clone(),
                d.editor().history_state(),
                d.editor().undo_depth(),
            )
        };
        let (baseline, graph, intended_camera) = test.update(|w, c| {
            let s = studio.read(c);
            let graph = s.flow_bounds().unwrap();
            let row = s.canvas_controls.borrow()["node-reveal-existing-row"]
                .bounds
                .get();
            assert!(
                graph.contains(&row.center()),
                "{locale:?} {graph:?}/{row:?}"
            );
            assert!(graph.bottom() <= w.viewport_size().height);
            assert!(matches!(s.camera, Camera::Fit));
            assert!(s.scroll.max_offset().y > px(0.));
            assert!(s.scroll.offset().y < px(0.));
            assert!(s.layout_trigger.is_focused(w));
            (snapshot(s), graph, s.camera_pose())
        });

        test.simulate_keystrokes("alt-3");
        paint(test);
        paint(test);
        let caller_focus = test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.document.editable().unwrap().view == View::Steps);
            let viewport = s.scroll.bounds();
            let row = s.canvas_controls.borrow()["node-reveal-existing-row"]
                .bounds
                .get();
            assert!(
                viewport.contains(&row.center()),
                "{locale:?} {viewport:?}/{row:?}"
            );
            assert!(viewport.bottom() <= w.viewport_size().height);
            assert!(s.scroll.max_offset().y > px(0.) && s.scroll.offset().y < px(0.));
            assert_eq!(snapshot(s), baseline);
            assert!(
                s.steps_focus.is_focused(w),
                "do not take focus away from the view control"
            );
            s.steps_focus.clone()
        });

        test.simulate_keystrokes("alt-1");
        paint(test);
        paint(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.flow_bounds(), Some(graph));
            let restored = s.camera_pose();
            assert!(restored.camera == intended_camera.camera);
            assert_eq!(restored.offset, intended_camera.offset);
            let row = s.canvas_controls.borrow()["node-reveal-existing-row"]
                .bounds
                .get();
            assert!(graph.contains(&row.center()));
            assert!(caller_focus.is_focused(w));
            assert_eq!(snapshot(s), baseline);
            assert!(s.navigation.reveal_journey.is_none());
        });

        // Re-arm, then use the genuine camera middle-pan before changing views.
        // A later physical move outranks the previous Reveal and cannot use its
        // round-trip checkpoint, even though selected ID and revision agree.
        reveal(test);
        let start = point(graph.left() + px(14.), graph.center().y);
        let end = start + point(px(0.), px(38.));
        test.simulate_mouse_down(start, MouseButton::Middle, Default::default());
        test.simulate_mouse_move(end, MouseButton::Middle, Default::default());
        test.simulate_mouse_up(end, MouseButton::Middle, Default::default());
        paint(test);
        let moved = studio.read_with(test, |s, _| s.scroll.offset());
        assert!(moved.y > intended_camera.offset.y);
        test.simulate_keystrokes("alt-3");
        paint(test);
        paint(test);
        test.update(|_, c| {
            let s = studio.read(c);
            assert!(s.document.editable().unwrap().view == View::Steps);
            assert_eq!(s.scroll.offset(), Point::default());
            assert_eq!(snapshot(s), baseline);
            assert!(s.navigation.reveal_journey.is_none());
        });
    }
}

#[gpui::test]
fn steps_return_reveals_exact_nested_step_after_responsive_aperture_change(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, from, to) in [
        (Locale::En, (1320., 768.), (1024., 660.)),
        (Locale::Vi, (352., 320.), (640., 430.)),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let id = Id::new("reveal-existing-row").unwrap();
        test.simulate_resize(size(px(from.0), px(from.1)));
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Responsive branch",
                EditorSession::new(builder()),
            ));
            draft.selected = Some(id.clone());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.choices.one_line = true;
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_keystrokes("alt-1 f");
        paint(test);
        studio.update_in(test, |s, w, c| w.focus(&s.layout_trigger, c));
        test.simulate_keystrokes("down home down down down down down down down down down enter");
        paint(test);
        let snap = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.selected.clone(),
                d.editor().history_state(),
                d.editor().undo_depth(),
                d.is_dirty(),
            )
        };
        let (original, camera, extent, baseline) = studio.read_with(test, |s, _| {
            let aperture = s.flow_bounds().unwrap();
            let card = s.canvas_controls.borrow()["node-reveal-existing-row"]
                .bounds
                .get();
            assert!(aperture.contains(&card.center()) && s.scroll.offset().y < px(0.));
            (aperture, s.camera, s.navigation.extent.get(), snap(s))
        });
        test.simulate_keystrokes("alt-3");
        paint(test);
        paint(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(matches!(
                s.navigation.reveal_journey.as_ref(),
                Some(Journey::InSteps(_))
            ));
            assert!(s.steps_focus.is_focused(w));
        });
        test.simulate_resize(size(px(to.0), px(to.1)));
        paint(test);
        let caller = test.update(|w, c| {
            let s = studio.read(c);
            assert!(matches!(
                s.navigation.reveal_journey.as_ref(),
                Some(Journey::InSteps(_))
            ));
            assert!(s.steps_focus.is_focused(w));
            s.steps_focus.clone()
        });
        test.simulate_keystrokes("alt-1");
        paint(test);
        paint(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let aperture = s.flow_bounds().unwrap();
            let row = s.canvas_controls.borrow()["node-reveal-existing-row"]
                .bounds
                .get();
            assert_ne!(aperture, original, "responsive aperture changed");
            assert!(
                !aperture.contains(&(row.center() - s.scroll.offset())),
                "zero-scroll would hide this exact card"
            );
            assert!(
                aperture.contains(&row.center()),
                "RESPONSIVE_REVEAL_RETURN_LOST_EXACT_NESTED_CARD"
            );
            assert!(s.camera == camera && caller.is_focused(w));
            assert_eq!(s.navigation.extent.get(), extent);
            assert_eq!(snap(s), baseline);
            assert!(s.navigation.reveal_journey.is_none());
        });
    }
}
