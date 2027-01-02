use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

#[gpui::test]
fn reveal_selected_after_fit_floor_keeps_zoom_and_refuses_retired_selection(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let body = (0..36)
        .map(|index| Node::Action {
            id: Id::new(&format!("reveal-{index}")).unwrap(),
            action: Action::Log {
                message: "Repeated authoring label".into(),
            },
        })
        .collect();
    let workflow = WorkflowDocument::new(Id::new("reveal-selection").unwrap(), 0, body).unwrap();
    let selected = Id::new("reveal-35").unwrap();
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 768.)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Real offscreen selection",
                EditorSession::new(workflow.clone()),
            ));
            draft.selected = Some(selected.clone());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_accessibility_activation();
        test.simulate_keystrokes("alt-3 alt-1 f");
        draw(test);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.selected.clone(),
                d.editor().history_state(),
                d.editor().undo_depth(),
                d.is_dirty(),
            )
        };
        let baseline = test.update(|w, c| {
            let s = studio.read(c);
            assert!(w.is_window_active());
            let viewport = s.flow_bounds().unwrap();
            let row = s.canvas_controls.borrow()["node-reveal-35"].bounds.get();
            assert!(matches!(s.camera, Camera::Fit));
            assert_eq!(
                s.camera.scale(
                    s.navigation.extent.get(),
                    (viewport.size.width.into(), viewport.size.height.into())
                ),
                READABLE_FIT_MIN
            );
            assert!(
                row.top() > viewport.bottom(),
                "{locale:?}: {row:?} outside {viewport:?}"
            );
            assert_eq!(s.scroll.offset(), Point::default());
            snapshot(s)
        });

        if locale == Locale::Vi {
            // Existing compact Layout trigger; no new toolbar hit target.
            studio.update_in(test, |s, w, c| w.focus(&s.layout_trigger, c));
            test.simulate_keystrokes("down home down down down down down down down down down");
            draw(test);
            let target = test.debug_bounds("layout-reveal-selected").unwrap();
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.navigation.layout_reveal.is_some());
                assert!(target.bottom() <= w.viewport_size().height);
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "MenuItem"
                        && node["aria"]["label"] == "Hiện bước đã chọn"
                }));
            });
            test.simulate_click(target.center(), Default::default());
        } else {
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("Reveal selected step");
            test.simulate_keystrokes("enter");
        }
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let actual = s.flow_bounds().unwrap();
            let bounds = s.canvas_controls.borrow()["node-reveal-35"].bounds.get();
            assert!(
                actual.contains(&bounds.center()),
                "{locale:?}: {actual:?} / {bounds:?}"
            );
            assert!(matches!(s.camera, Camera::Fit));
            assert_eq!(
                s.camera.scale(
                    s.navigation.extent.get(),
                    (actual.size.width.into(), actual.size.height.into())
                ),
                READABLE_FIT_MIN
            );
            assert!(s.scroll.offset().y < px(0.));
            assert_eq!(snapshot(s), baseline);
            assert!(s.menu.is_none() && s.palette.is_none());
            if locale == Locale::Vi {
                assert!(s.layout_trigger.is_focused(w));
            } else {
                assert!(s.focus.is_focused(w));
            }
        });

        // Reopen the real menu, then retire its captured selection without
        // changing the workflow/revision. Its pointer must not follow the new
        // selection or pan the viewport; positive above proves the route.
        test.simulate_keystrokes("f");
        studio.update_in(test, |s, w, c| w.focus(&s.layout_trigger, c));
        test.simulate_keystrokes("down home down down down down down down down down down");
        draw(test);
        let retired = test.debug_bounds("layout-reveal-selected").unwrap();
        assert!(studio.read_with(test, |s, _| s.navigation.layout_reveal.is_some()));
        studio.update_in(test, |s, _, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("reveal-34").unwrap());
            c.notify();
        });
        draw(test);
        test.simulate_click(retired.center(), Default::default());
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let now = snapshot(s);
            assert_eq!(now.1.as_ref().unwrap().as_str(), "reveal-34");
            assert_eq!(
                (now.0, now.2, now.3, now.4),
                (baseline.0, baseline.2, baseline.3, baseline.4)
            );
            assert_eq!(s.scroll.offset(), Point::default());
            assert!(matches!(s.camera, Camera::Fit));
            assert!(s.layout_trigger.is_focused(w));
        });
    }
}
