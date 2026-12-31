use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};

const SELECTED: &str = "return-overview-34";
const CARD: &str = "node-return-overview-34";

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.simulate_next_frame(c);
        w.draw(c).clear(c);
    });
}

fn mount<'a>(
    app: &'a mut TestAppContext,
    locale: Locale,
    mode: &str,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    let mut wire: Value =
        serde_json::from_str(include_str!("../../samples/route-request.lwflow")).unwrap();
    let sample = wire["body"][0]["else"][0].clone();
    wire["body"][0]["else"] = Value::Array(
        (0..35)
            .map(|i| {
                let mut step = sample.clone();
                step["id"] = json!(format!("return-overview-{i:02}"));
                step
            })
            .collect(),
    );
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("SETUP: editable Flowchart");
    };
    test.simulate_resize(size(px(1640.), px(900.)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.choices.one_line = true;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Fixture",
            w,
            c,
        );
        w.activate_window();
    });
    test.simulate_keystrokes(&format!("{mode} ctrl-0 end"));
    draw(test);
    (studio, test)
}

/// Closing a docked Overview widens the graph again. The camera must not move
/// except where that wider aperture itself lowers the largest scroll offset.
fn kept_pose(s: &Studio, before: CameraPose) -> bool {
    let max = s.scroll.max_offset();
    let now = s.camera_pose();
    now.camera == before.camera
        && (now.offset.x - before.offset.x.clamp(-max.x, px(0.))).abs() <= px(0.02)
        && (now.offset.y - before.offset.y.clamp(-max.y, px(0.))).abs() <= px(0.02)
}

fn open_overview(test: &mut VisualTestContext) {
    let toggle = test.debug_bounds("flowchart-overview-toggle").unwrap();
    test.simulate_click(toggle.center(), Default::default());
    draw(test);
}

#[gpui::test]
fn opening_bottom_overview_keeps_a_previously_visible_step_in_view(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, "alt-1");
    test.simulate_resize(size(px(520.), px(720.)));
    let selected = Id::new("return-overview-18").unwrap();
    let card = format!("node-{}", selected.as_str());

    for (camera, keyboard) in [
        (Camera::Actual, false),
        (Camera::Manual(0.85), true),
        (Camera::Fit, false),
    ] {
        studio.update_in(test, |s, _w, c| {
            s.camera = camera;
            s.document.editable_mut().unwrap().selected = Some(selected.clone());
            c.notify();
        });
        draw(test);
        // Place the card inside the future strip, above it, and below the
        // closed viewport before activating the Overview button.
        for (gap, covered) in [(12., true), (160., false), (-180., false)] {
            studio.update_in(test, |s, w, c| {
                let shell = s.measure_shell(w, c.text_scale_factor());
                let (width, height) = shell.graph_viewport();
                assert!(width <= BOTTOM_MAX_CANVAS && height > BOTTOM_STRIP_HEIGHT);
                let viewport = s.flow_bounds().unwrap();
                let bounds = s.canvas_controls.borrow()[&card].bounds.get();
                let offset = s.scroll.offset();
                s.scroll_to(
                    point(
                        offset.x + viewport.center().x - bounds.center().x,
                        offset.y + viewport.bottom() - bounds.bottom() - px(gap),
                    ),
                    w,
                );
            });
            draw(test);
            let (before, viewport, bounds) = studio.read_with(test, |s, _| {
                (
                    s.camera_pose(),
                    s.flow_bounds().unwrap(),
                    s.canvas_controls.borrow()[&card].bounds.get(),
                )
            });
            assert_eq!(viewport.contains(&bounds.center()), gap > 0.);
            assert!((viewport.bottom() - bounds.bottom() - px(gap)).abs() <= px(0.5));
            if covered {
                assert!(bounds.top() > viewport.bottom() - px(BOTTOM_STRIP_HEIGHT));
            }
            if keyboard {
                test.update(|w, c| {
                    let toggle = studio
                        .read(c)
                        .navigation
                        .overview
                        .toggle
                        .get()
                        .unwrap()
                        .clone();
                    w.focus(&toggle, c);
                });
                draw(test);
                test.simulate_keystrokes("enter");
                test.simulate_event(gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                });
            } else {
                open_overview(test);
            }
            for _ in 0..3 {
                draw(test);
            }
            assert!(
                test.debug_bounds("flowchart-overview-bottom-strip")
                    .is_some()
            );
            let opened = studio.read_with(test, |s, _| {
                let aperture = s.flow_bounds().unwrap();
                let current = s.canvas_controls.borrow()[&card].bounds.get();
                assert_eq!(aperture.size.height, viewport.size.height - px(BOTTOM_STRIP_HEIGHT));
                if covered {
                    assert!(
                        current.bottom() <= aperture.bottom() + px(0.5)
                            && current.top() >= aperture.top(),
                        "opening Overview covered the selected step: {current:?} outside {aperture:?}"
                    );
                    let expected = before.offset.y + aperture.bottom() - bounds.bottom();
                    assert!((s.scroll.offset().y - expected).abs() <= px(0.5));
                } else {
                    assert_eq!(s.scroll.offset().y, before.offset.y);
                }
                assert_eq!(s.scroll.offset().x, before.offset.x);
                assert!(s.camera == camera);
                assert_eq!(s.document.editable().unwrap().selected.as_ref(), Some(&selected));
                s.camera_pose()
            });
            if keyboard {
                test.simulate_keystrokes("escape");
            } else {
                let toggle = test.debug_bounds("flowchart-overview-toggle").unwrap();
                test.simulate_click(toggle.center(), Default::default());
            }
            draw(test);
            draw(test);
            assert!(
                test.debug_bounds("flowchart-overview-bottom-strip")
                    .is_none()
            );
            assert!(studio.read_with(test, |s, _| s.camera_pose()) == opened);
        }
    }
}

/// The end of the workflow stands at the lower edge, as far as the canvas goes.
#[gpui::test]
fn a_docked_overview_stops_where_the_canvas_ends(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, "alt-1");
    test.simulate_resize(size(px(520.), px(720.)));
    let last = Id::new(SELECTED).unwrap();
    for camera in [Camera::Manual(0.8), Camera::Actual, Camera::Fit] {
        studio.update_in(test, |s, _, c| {
            s.camera = camera;
            s.document.editable_mut().unwrap().selected = Some(last.clone());
            c.notify();
        });
        draw(test);
        draw(test);
        studio.update_in(test, |s, w, _| {
            s.scroll_to(point(s.scroll.offset().x, px(-1e6)), w);
        });
        draw(test);
        let before = studio.read_with(test, |s, _| {
            let card = s.canvas_controls.borrow()[CARD].bounds.get();
            assert!(s.flow_bounds().unwrap().contains(&card.center()));
            s.camera_pose()
        });
        open_overview(test);
        let mut seen = Vec::new();
        for _ in 0..4 {
            draw(test);
            seen.push(
                studio.read_with(test, |s, _| (s.scroll.offset().y, s.scroll.max_offset().y)),
            );
        }
        assert!(
            test.debug_bounds("flowchart-overview-bottom-strip")
                .is_some()
        );
        studio.read_with(test, |s, _| {
            let aperture = s.flow_bounds().unwrap();
            let card = s.canvas_controls.borrow()[CARD].bounds.get();
            assert!(
                card.top() >= aperture.top() && card.bottom() <= aperture.bottom() + px(0.5),
                "{seen:?}: {card:?} outside {aperture:?}"
            );
            assert!(
                -s.scroll.offset().y <= s.scroll.max_offset().y + px(0.5),
                "{seen:?}"
            );
        });
        test.simulate_keystrokes("escape");
        draw(test);
        draw(test);
        assert!(
            studio.read_with(test, |s, _| kept_pose(s, before)),
            "{seen:?} {:?} {:?}",
            before.offset,
            studio.read_with(test, |s, _| s.scroll.offset()),
        );
    }
}

#[gpui::test]
fn overview_back_restores_exact_original_position_and_card_in_both_orientations(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, orientation) in [(Locale::En, "alt-1"), (Locale::Vi, "alt-4")] {
        let (studio, test) = mount(cx, locale, orientation);
        let (pose, wire, history, focus) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let card = &controls[CARD];
            assert!(card.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert_ne!(s.scroll.offset(), Point::default());
            assert!(matches!(s.camera, Camera::Actual));
            (
                s.camera_pose(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
                card.focus.clone(),
            )
        });
        open_overview(test);
        let map = test.debug_bounds("flowchart-overview-map").unwrap();
        let back = test.debug_bounds("flowchart-overview-back").unwrap();
        let reveal = test.debug_bounds("flowchart-overview-reveal").unwrap();
        assert!(back.right() < reveal.left() && back.bottom() < map.top());
        test.simulate_keystrokes("home");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let controls = s.canvas_controls.borrow();
            assert!(
                !s.flow_bounds()
                    .unwrap()
                    .contains(&controls[CARD].bounds.get().center())
            );
            assert_ne!(s.scroll.offset(), pose.offset);
            assert!(
                s.navigation
                    .overview
                    .current
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .focus
                    .is_focused(w)
            );
        });

        if locale == Locale::Vi {
            test.simulate_keystrokes("ctrl-enter");
        } else {
            test.simulate_click(back.center(), Default::default());
        }
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            assert!(s.camera_pose() == pose && focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&controls[CARD].bounds.get().center())
            );
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), SELECTED);
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn overview_back_refuses_a_retired_same_id_epoch_and_escape_keeps_pan(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, "alt-1");
    open_overview(test);
    assert!(test.debug_bounds("flowchart-overview-back").is_some());
    test.simulate_keystrokes("home");
    draw(test);
    let explored = studio.read_with(test, |s, _| s.camera_pose());

    // A legitimately different selection gets a new epoch. Even restoring
    // the same stable ID cannot reactivate the retired opening receipt.
    for node in ["return-overview-33", SELECTED] {
        studio.update_in(test, |s, _, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new(node).unwrap());
            c.notify();
        });
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-back").is_none());
    }
    test.simulate_keystrokes("ctrl-enter");
    draw(test);
    assert!(test.debug_bounds("flowchart-overview-map").is_some());
    test.simulate_keystrokes("escape");
    draw(test);
    assert!(test.debug_bounds("flowchart-overview-map").is_none());
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(s.camera_pose() == explored);
        assert!(s.navigation.overview.toggle.get().unwrap().is_focused(w));
        assert_eq!(
            s.document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str(),
            SELECTED
        );
    });

    // A fresh Overview from an already-offscreen card offers stock Reveal,
    // not Back to an origin that never exposed the selected step.
    open_overview(test);
    assert!(test.debug_bounds("flowchart-overview-reveal").is_some());
    assert!(test.debug_bounds("flowchart-overview-back").is_none());
}

#[gpui::test]
fn cancel_command_search_from_overview_keeps_the_exact_exploration_and_back_target(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, orientation) in [(Locale::En, "alt-1"), (Locale::Vi, "alt-4")] {
        let (studio, test) = mount(cx, locale, orientation);
        let (opening, focus, wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let paint = &s.canvas_controls.borrow()[CARD];
            assert!(paint.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&paint.bounds.get().center())
            );
            (
                s.camera_pose(),
                paint.focus.clone(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });
        open_overview(test);
        assert!(test.debug_bounds("flowchart-overview-back").is_some());
        test.simulate_keystrokes("home");
        draw(test);
        let (visit, explored) = test.update(|w, c| {
            let s = studio.read(c);
            let visit = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(visit.focus.is_focused(w));
            assert!(s.camera_pose() != opening);
            assert!(
                !s.flow_bounds()
                    .unwrap()
                    .contains(&s.canvas_controls.borrow()[CARD].bounds.get().center())
            );
            (visit, s.camera_pose())
        });

        test.simulate_keystrokes("ctrl-k");
        test.simulate_input(if locale == Locale::En {
            "Focus selected step"
        } else {
            "Đặt tiêu điểm vào bước đã chọn"
        });
        draw(test);
        assert!(test.debug_bounds("command-palette").is_some());
        assert!(test.debug_bounds("command-active").is_some());
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.palette.is_some() && w.is_window_active());
            assert!(!visit.focus.is_focused(w) && s.camera_pose() == explored);
        });
        test.simulate_keystrokes("escape");
        draw(test);
        assert!(test.debug_bounds("command-palette").is_none());
        assert!(
            test.debug_bounds("flowchart-overview-map").is_some(),
            "{locale:?}: A90_INTENDED_STOCK_RED: Cancel lost the exact Overview after command lookup"
        );
        test.update(|w, c| {
            let s = studio.read(c);
            let current = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(Rc::ptr_eq(&visit, &current) && current.focus.is_focused(w));
            assert!(s.camera_pose() == explored);
        });
        assert!(test.debug_bounds("flowchart-overview-back").is_some());
        test.simulate_keystrokes("ctrl-enter");
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.camera_pose() == opening && focus.is_focused(w));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), SELECTED);
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn accepted_focus_selected_command_does_not_restore_the_overview_it_replaces(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, "alt-1");
    let (wire, history) = studio.read_with(test, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            draft.portable_test_wire().unwrap(),
            draft.editor().history_state(),
        )
    });
    open_overview(test);
    test.simulate_keystrokes("home");
    draw(test);
    test.simulate_keystrokes("ctrl-k");
    test.simulate_input("Focus selected step");
    draw(test);
    assert!(test.debug_bounds("command-active").is_some());
    test.simulate_keystrokes("enter");
    draw(test);
    assert!(test.debug_bounds("command-palette").is_none());
    assert!(test.debug_bounds("flowchart-overview-map").is_none());
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let card = &s.canvas_controls.borrow()[CARD];
        assert!(card.focus.is_focused(w));
        assert!(
            s.flow_bounds()
                .unwrap()
                .contains(&card.bounds.get().center())
        );
        assert!(matches!(s.camera, Camera::Actual));
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), SELECTED);
        assert_eq!(draft.portable_test_wire().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
    });
}

#[gpui::test]
fn offscreen_overview_reveal_returns_keyboard_to_the_exact_visible_authoring_card(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, orientation, keyboard) in
        [(Locale::En, "alt-1", false), (Locale::Vi, "alt-4", true)]
    {
        let (studio, test) = mount(cx, locale, orientation);
        let (wire, history, focus, camera) = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let control = &s.canvas_controls.borrow()[CARD];
            assert!(control.focus.is_focused(w));
            assert_eq!(d.selected.as_ref().map(Id::as_str), Some(SELECTED));
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                control.focus.clone(),
                s.camera,
            )
        });

        // Keep a real map pan, then reopen from the same offscreen selection.
        // That second visit has no valid historical Back destination.
        open_overview(test);
        test.simulate_keystrokes("home escape");
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        open_overview(test);
        assert!(test.debug_bounds("flowchart-overview-back").is_none());
        assert!(
            test.debug_bounds("flowchart-overview-focus-revealed")
                .is_none()
        );
        let offscreen = test.update(|w, c| {
            let s = studio.read(c);
            let view = s.flow_bounds().unwrap();
            let card = s.canvas_controls.borrow()[CARD].bounds.get();
            let visit = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(visit.caller.is_none() && visit.focus.is_focused(w));
            assert!(!view.contains(&card.center()));
            s.camera_pose()
        });
        test.simulate_keystrokes("ctrl-enter");
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_some());
        assert!(studio.read_with(test, |s, _| s.camera_pose() == offscreen));

        let reveal = test.debug_bounds("flowchart-overview-reveal").unwrap();
        test.simulate_click(reveal.center(), Default::default());
        draw(test);
        let revealed = test.update(|w, c| {
            let s = studio.read(c);
            let view = s.flow_bounds().unwrap();
            let card = &s.canvas_controls.borrow()[CARD];
            let visit = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(view.contains(&card.bounds.get().center()));
            assert!(visit.focus.is_focused(w) && !focus.is_focused(w));
            assert!(s.camera == camera && s.camera_pose() != offscreen);
            s.camera_pose()
        });
        assert!(
            test.debug_bounds("flowchart-overview-focus-revealed")
                .is_some(),
            "A98_INTENDED_STOCK_RED: explicit Reveal made the exact card visible but offers no direct authoring focus"
        );

        // A later deliberate pan retires this particular visible handoff.
        test.simulate_keystrokes("home");
        draw(test);
        let panned = test.update(|_, c| {
            let s = studio.read(c);
            let pane = s.flow_bounds().unwrap();
            let card = &s.canvas_controls.borrow()[CARD];
            assert!(!pane.contains(&card.bounds.get().center()));
            assert!(s.camera_pose() != revealed);
            s.camera_pose()
        });
        test.simulate_keystrokes("ctrl-enter");
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_some());
        assert!(
            test.debug_bounds("flowchart-overview-focus-revealed")
                .is_none()
        );
        assert!(studio.read_with(test, |s, _| s.camera_pose() == panned));

        let reveal = test.debug_bounds("flowchart-overview-reveal").unwrap();
        test.simulate_click(reveal.center(), Default::default());
        draw(test);
        let rerevealed = studio.read_with(test, |s, _| s.camera_pose());
        let continuation = test
            .debug_bounds("flowchart-overview-focus-revealed")
            .unwrap();
        let map = test.debug_bounds("flowchart-overview-map").unwrap();
        assert!(continuation.bottom() < map.top() && continuation.left() >= map.left());
        if keyboard {
            test.simulate_keystrokes("ctrl-enter");
        } else {
            test.simulate_click(continuation.center(), Default::default());
        }
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let viewport = s.flow_bounds().unwrap();
            assert!(focus.is_rendered(w) && focus.is_focused(w));
            assert!(viewport.contains(&s.canvas_controls.borrow()[CARD].bounds.get().center()));
            assert!(kept_pose(s, rerevealed) && s.camera == camera);
            assert_eq!(d.selected.as_ref().map(Id::as_str), Some(SELECTED));
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn open_overview_retargets_a_different_authored_branch_card_without_restoring_old_camera(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, orientation, keyboard) in
        [(Locale::En, "alt-1", false), (Locale::Vi, "alt-4", true)]
    {
        let (studio, test) = mount(cx, locale, orientation);
        let (wire, history, initial) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.canvas_controls.borrow()[CARD].focus.is_focused(w));
            assert_eq!(draft.selected.as_ref().map(Id::as_str), Some(SELECTED));
            (
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
                s.camera_pose(),
            )
        });

        // The same Overview opened from an actual visible caller has historical Back.
        open_overview(test);
        let map = test.debug_bounds("flowchart-overview-map").unwrap();
        let back = test.debug_bounds("flowchart-overview-back").unwrap();
        let reveal = test.debug_bounds("flowchart-overview-reveal").unwrap();
        let (visit, node, click, focus) = test.update(|w, c| {
            let s = studio.read(c);
            let view = s.flow_bounds().unwrap();
            let visit = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(visit.focus.is_focused(w) && visit.caller.is_some());
            let controls = s.canvas_controls.borrow();
            // Select a different real nested Else action where the map does not cover it.
            let (node, click, focus) = (28..34)
                .rev()
                .find_map(|i| {
                    let node = Id::new(&format!("return-overview-{i:02}")).unwrap();
                    let control = controls.get(&format!("node-{}", node.as_str()))?;
                    let center = control.bounds.get().center();
                    (control.drawn
                        && control.focus.is_rendered(w)
                        && control.node.as_ref() == Some(&node)
                        && view.contains(&center)
                        && !map.contains(&center)
                        && !back.contains(&center)
                        && !reveal.contains(&center))
                    .then(|| (node, center, control.focus.clone()))
                })
                .expect("SETUP: real visible nested sibling outside the Overview HUD");
            (visit, node, click, focus)
        });
        test.simulate_click(click, Default::default());
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let current = s.navigation.overview.current.borrow().clone().unwrap();
            assert!(Rc::ptr_eq(&current, &visit) && focus.is_focused(w));
            assert_eq!(
                s.document.editable().unwrap().selected.as_ref(),
                Some(&node)
            );
            let previous = &visit.caller.as_ref().unwrap().selection;
            let live = visit.selection.borrow();
            assert_eq!(live.as_ref().unwrap().id, node);
            assert!(!Rc::ptr_eq(&live.as_ref().unwrap().epoch, &previous.epoch));
        });
        assert!(test.debug_bounds("flowchart-overview-back").is_none());
        assert!(
            test.debug_bounds("flowchart-overview-focus-revealed")
                .is_none()
        );

        // Bring the same map back to focus, then genuinely pan away.
        let map = test.debug_bounds("flowchart-overview-map").unwrap();
        test.simulate_click(map.center(), Default::default());
        draw(test);
        test.update(|w, _| assert!(visit.focus.is_focused(w)));
        test.simulate_keystrokes("home");
        draw(test);
        let away = test.update(|w, c| {
            let s = studio.read(c);
            assert!(visit.focus.is_focused(w));
            let card = &s.canvas_controls.borrow()[&format!("node-{}", node.as_str())];
            assert!(
                !s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            s.camera_pose()
        });
        test.simulate_keystrokes("ctrl-enter");
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_some());
        assert!(studio.read_with(test, |s, _| s.camera_pose() == away));

        let enter = gpui::Keystroke::parse("enter").unwrap();
        test.simulate_event(KeyDownEvent {
            keystroke: enter.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        assert!(studio.read_with(test, |s, _| s.camera_pose() == away));
        test.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        draw(test);
        let revealed = test.update(|w, c| {
            let s = studio.read(c);
            let card = &s.canvas_controls.borrow()[&format!("node-{}", node.as_str())];
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert!(visit.focus.is_focused(w) && !focus.is_focused(w));
            assert!(s.camera == initial.camera && s.camera_pose() != away);
            s.camera_pose()
        });
        assert!(test.debug_bounds("flowchart-overview-back").is_none());
        let resume = test
            .debug_bounds("flowchart-overview-focus-revealed")
            .expect("A99_INTENDED_STOCK_RED: same Overview revealed the newly selected Else step but still refuses its new focus continuation");
        if keyboard {
            test.simulate_keystrokes("ctrl-enter");
        } else {
            test.simulate_click(resume.center(), Default::default());
        }
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let card = &s.canvas_controls.borrow()[&format!("node-{}", node.as_str())];
            assert!(focus.is_focused(w) && card.focus == focus);
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert!(kept_pose(s, revealed));
            assert_eq!(d.selected.as_ref(), Some(&node));
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn overview_without_caller_focuses_visible_selected_card_without_repan(cx: &mut TestAppContext) {
    cx.update(bind_keys);
    for (locale, mode) in [(Locale::En, "alt-1"), (Locale::Vi, "alt-4")] {
        let (studio, test) = mount(cx, locale, mode);
        open_overview(test);
        test.simulate_keystrokes("home escape");
        draw(test);
        open_overview(test);
        assert!(test.debug_bounds("flowchart-overview-back").is_none());
        assert!(
            test.debug_bounds("flowchart-overview-focus-visible")
                .is_none()
        );
        test.simulate_keystrokes("end");
        draw(test);
        let pose = studio.read_with(test, |s, _| {
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&s.canvas_controls.borrow()[CARD].bounds.get().center())
            );
            s.camera_pose()
        });
        let action = test
            .debug_bounds("flowchart-overview-focus-visible")
            .expect("OVERVIEW_VISIBLE_SELECTION_FOCUS_MISSING");
        if locale == Locale::En {
            test.simulate_click(action.center(), Default::default());
        } else {
            test.simulate_keystrokes("ctrl-enter");
        }
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.canvas_controls.borrow()[CARD].focus.is_focused(w));
            assert!(kept_pose(s, pose));
            assert_eq!(d.selected.as_ref().map(Id::as_str), Some(SELECTED));
            assert!(!d.editor().can_undo());
        });
    }
}

fn open_window(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    mount(cx, Locale::En, "alt-1")
}

fn press(test: &mut VisualTestContext, selector: &'static str) {
    let at = test.debug_bounds(selector).unwrap().center();
    test.simulate_click(at, Default::default());
    draw(test);
}

#[gpui::test]
fn a_zoom_and_back_leaves_no_way_back_that_does_nothing(cx: &mut TestAppContext) {
    let (studio, test) = open_window(cx);
    open_overview(test);
    assert!(test.debug_bounds("flowchart-overview-back").is_some());
    let at = studio.read_with(test, |s, _| s.camera_pose());
    press(test, "zoom-in");
    test.simulate_keystrokes("ctrl-0");
    draw(test);
    draw(test);
    studio.read_with(test, |s, _| assert!(s.camera == at.camera, "the same size"));
    assert!(test.debug_bounds("flowchart-overview-map").is_some());
    assert!(test.debug_bounds("flowchart-overview-back").is_none());
    if test
        .debug_bounds("flowchart-overview-focus-visible")
        .is_none()
    {
        press(test, "flowchart-overview-reveal");
    }
    press(test, "flowchart-overview-focus-visible");
    assert!(test.debug_bounds("flowchart-overview-map").is_none());
    test.update(|w, c| {
        let controls = studio.read(c).canvas_controls.borrow();
        assert!(controls[CARD].focus.is_focused(w));
    });
}

#[gpui::test]
fn a_press_on_the_map_closes_the_menu_over_it(cx: &mut TestAppContext) {
    let (studio, test) = open_window(cx);
    test.simulate_resize(size(px(800.), px(700.)));
    draw(test);
    draw(test);
    open_overview(test);
    let map = test.debug_bounds("flowchart-overview-map").unwrap();
    let focus = studio.read_with(test, |s, _| {
        let visit = s.navigation.overview.current.borrow().clone().unwrap();
        assert!(visit.placement == OverviewPlacement::Floating);
        visit.focus.clone()
    });
    for (menu, name) in [
        (Menu::File, "file-menu"),
        (Menu::Layout, "canvas-layout-menu"),
    ] {
        studio.update_in(test, |s, w, c| s.open_menu(menu, w, c));
        draw(test);
        assert_eq!(test.debug_bounds("flowchart-overview-map"), Some(map));
        // A corner of the map that the menu leaves free.
        let menu = test.debug_bounds(name).unwrap();
        let inside = map.inset(px(6.));
        let corners = [inside.origin, inside.top_right(), inside.bottom_left()];
        let mut free = corners.into_iter().chain([inside.bottom_right()]);
        let at = free.find(|at| !menu.contains(at)).unwrap();
        test.simulate_click(at, Default::default());
        test.update(|w, c| {
            assert!(studio.read(c).menu.is_none());
            assert!(!focus.is_focused(w), "the menu was asked, not the map");
        });
        draw(test);
        assert_eq!(test.debug_bounds("flowchart-overview-map"), Some(map));
    }
    // And with no menu it is the map again.
    test.simulate_click(map.center(), Default::default());
    test.update(|w, _| assert!(focus.is_focused(w)));
}

#[gpui::test]
fn the_button_of_the_map_stays_when_a_docked_map_closes_in_a_low_canvas(cx: &mut TestAppContext) {
    let (studio, test) = open_window(cx);
    let map = "flowchart-overview-map";
    let toggle = "flowchart-overview-toggle";
    let mut low = 0;
    for height in (260..=480).step_by(20) {
        test.simulate_resize(size(px(400.), px(height as f32)));
        draw(test);
        draw(test);
        if test.debug_bounds(toggle).is_none() {
            continue;
        }
        for way in ["escape", toggle, "flowchart-overview-focus-visible"] {
            open_overview(test);
            draw(test);
            assert!(test.debug_bounds(map).is_some(), "{height}");
            let seen = studio.read_with(test, |s, _| s.flow_bounds().unwrap().size.height);
            low += usize::from(seen < px(BOTTOM_STRIP_HEIGHT + BOTTOM_MIN_GRAPH));
            if way == "escape" {
                test.simulate_keystrokes(way);
            } else if let Some(button) = test.debug_bounds(way) {
                test.simulate_click(button.center(), Default::default());
            } else {
                // Nothing selected is in view. The next way starts closed.
                test.simulate_keystrokes("escape");
            }
            // The very first frame after it, with no other one asked for.
            assert!(test.debug_bounds(map).is_none(), "{height} {way}");
            assert!(test.debug_bounds(toggle).is_some(), "{height} {way}");
            draw(test);
        }
    }
    assert!(low > 0, "a canvas that is too low while the map is open");
}
