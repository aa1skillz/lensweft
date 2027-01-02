use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

const TARGET: &str = "focus-exact-selected";
const PREVIOUS: &str = "focus-previous-sibling";
const TARGET_ELEMENT: &str = "node-focus-exact-selected";
const PREVIOUS_ELEMENT: &str = "node-focus-previous-sibling";

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

fn mount(
    app: &mut TestAppContext,
    locale: Locale,
    width: f32,
    height: f32,
) -> (Entity<Studio>, &mut VisualTestContext) {
    mount_with_trailing_root_steps(app, locale, width, height, 0)
}

fn mount_with_trailing_root_steps(
    app: &mut TestAppContext,
    locale: Locale,
    width: f32,
    height: f32,
    trailing: usize,
) -> (Entity<Studio>, &mut VisualTestContext) {
    let id = |value: &str| Id::new(value).unwrap();
    let action = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Same visible title".into(),
        },
    };
    let doc = WorkflowDocument::new(
        id("selected-card-keyboard-handoff"),
        0,
        std::iter::once(Node::If {
            id: id("outer-if"),
            condition: true,
            then_body: vec![Node::If {
                id: id("inner-if"),
                condition: false,
                then_body: (0..32)
                    .map(|i| action(&format!("prefix-{i:02}")))
                    .chain([action(PREVIOUS), action(TARGET)])
                    .collect(),
                else_body: vec![action("opposite-arm")],
            }],
            else_body: vec![action("other-arm")],
        })
        .chain((0..trailing).map(|i| action(&format!("post-branch-{i:02}"))))
        .collect(),
    )
    .unwrap();
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(width), px(height)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        let mut draft = Draft::new(WorkflowDraft::new(
            "Exact selected card",
            EditorSession::new(doc),
        ));
        draft.selected = Some(id(TARGET));
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.choices.one_line = true;
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
        w.activate_window();
    });
    test.simulate_keystrokes("alt-1 f");
    draw(test);
    (studio, test)
}

fn layout_open(studio: &Entity<Studio>, test: &mut VisualTestContext) {
    studio.update_in(test, |s, w, c| w.focus(&s.layout_trigger, c));
    test.simulate_keystrokes("down home down down down down down down down down down down");
    draw(test);
}

#[gpui::test]
fn focus_selected_card_resumes_keyboard_navigation_without_changing_zoom_or_history(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });

    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 780.)] {
        let (studio, test) = mount(cx, locale, width, height);
        let (wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let viewport = s.flow_bounds().unwrap();
            let card = &s.canvas_controls.borrow()[TARGET_ELEMENT];
            assert!(w.is_window_active() && matches!(s.camera, Camera::Fit));
            assert!(card.bounds.get().top() > viewport.bottom());
            assert!(!card.focus.is_focused(w));
            (d.portable_test_wire().unwrap(), d.editor().history_state())
        });

        if locale == Locale::Vi {
            // Existing Reveal pans, but deliberately leaves focus with
            // Layout. Don't silently change that established behavior.
            studio.update_in(test, |s, w, c| w.focus(&s.layout_trigger, c));
            test.simulate_keystrokes(
                "down home down down down down down down down down down enter",
            );
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.layout_trigger.is_focused(w));
                assert!(
                    s.flow_bounds().unwrap().contains(
                        &s.canvas_controls.borrow()[TARGET_ELEMENT]
                            .bounds
                            .get()
                            .center()
                    )
                );
            });
            // Distinct explicit Focus replaces neither Reveal nor whole Fit.
            layout_open(&studio, test);
            let item = test.debug_bounds("layout-focus-selected").unwrap();
            test.update(|w, _| {
                assert!(item.top() >= px(0.) && item.bottom() <= w.viewport_size().height);
            });
            test.simulate_click(item.center(), Default::default());
        } else {
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("Focus selected step");
            assert!(test.debug_bounds("command-active").is_some());
            test.simulate_keystrokes("enter");
        }
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let viewport = s.flow_bounds().unwrap();
            let card = &s.canvas_controls.borrow()[TARGET_ELEMENT];
            assert!(s.menu.is_none() && s.palette.is_none());
            assert!(card.focus.is_focused(w) && viewport.contains(&card.bounds.get().center()));
            assert!(matches!(s.camera, Camera::Fit));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), TARGET);
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
        test.simulate_keystrokes("up");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(
                s.canvas_controls.borrow()[PREVIOUS_ELEMENT]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), PREVIOUS);
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
        });
    }
}

#[gpui::test]
fn focus_selected_reveals_a_clipped_card_with_minimal_pan_without_editing(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, 1320., 780.);
    test.update(|_, c| {
        let s = studio.read(c);
        let viewport = s.flow_bounds().unwrap();
        let bounds = s.canvas_controls.borrow()[TARGET_ELEMENT].bounds.get();
        let desired_top = viewport.bottom() - bounds.size.height * 0.5 - px(4.);
        let offset = s.scroll.offset();
        s.scroll
            .set_offset(point(offset.x, offset.y + desired_top - bounds.top()));
    });
    draw(test);
    let (camera, offset, excess, wire, history) = test.update(|_, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        let viewport = s.flow_bounds().unwrap();
        let bounds = s.canvas_controls.borrow()[TARGET_ELEMENT].bounds.get();
        assert!(viewport.contains(&bounds.center()));
        assert!(bounds.bottom() > viewport.bottom());
        assert!(bounds.left() >= viewport.left() && bounds.right() <= viewport.right());
        (
            s.camera,
            s.scroll.offset(),
            bounds.bottom() - viewport.bottom(),
            d.portable_test_wire().unwrap(),
            d.editor().history_state(),
        )
    });
    test.simulate_keystrokes("ctrl-k");
    test.simulate_input("Focus selected step");
    test.simulate_keystrokes("enter");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let viewport = s.flow_bounds().unwrap();
        let card = &s.canvas_controls.borrow()[TARGET_ELEMENT];
        let bounds = card.bounds.get();
        assert!(bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom() + px(1.));
        assert_eq!(s.scroll.offset().x, offset.x);
        assert!(f32::from(s.scroll.offset().y - (offset.y - excess)).abs() <= 1.);
        assert!(s.camera == camera && card.focus.is_focused(w));
        assert!(draft.view == View::Flowchart);
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), TARGET);
        assert_eq!(draft.portable_test_wire().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
    });
}

#[gpui::test]
fn focus_selected_offscreen_card_uses_minimal_pan_and_preserves_the_visible_axis(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::En, 640., 460.), (Locale::Vi, 432., 320.)] {
        let (studio, test) = mount(cx, locale, width, height);
        test.simulate_keystrokes("ctrl-0");
        draw(test);
        studio.read_with(test, |s, _| s.scroll.set_offset(point(px(-12.), px(0.))));
        draw(test);
        let (offset, needed_y, wire, history) = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            let a = s.flow_bounds().unwrap();
            let bounds = s.canvas_controls.borrow()[TARGET_ELEMENT].bounds.get();
            assert!(s.camera == Camera::Actual && s.scroll.offset().x == px(-12.));
            assert!(bounds.left() >= a.left() && bounds.right() <= a.right());
            assert!(bounds.top() > a.bottom() && bounds.size.height <= a.size.height);
            assert!((bounds.center().x - a.center().x).abs() > px(1.));
            (
                s.scroll.offset(),
                a.bottom() - bounds.bottom(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
            )
        });
        test.simulate_keystrokes("ctrl-k");
        test.simulate_input(if locale == Locale::Vi {
            "Đặt tiêu điểm vào bước đã chọn"
        } else {
            "Focus selected step"
        });
        draw(test);
        assert!(test.debug_bounds("command-active").is_some());
        test.simulate_keystrokes("enter");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let cards = s.canvas_controls.borrow();
            let card = &cards[TARGET_ELEMENT];
            let a = s.flow_bounds().unwrap();
            let bounds = card.bounds.get();
            assert_eq!(
                s.scroll.offset().x,
                offset.x,
                "OFFSCREEN_FOCUS_RESET_VISIBLE_CROSS_AXIS"
            );
            assert!((s.scroll.offset().y - (offset.y + needed_y)).abs() <= px(1.));
            assert!(bounds.top() >= a.top() && bounds.bottom() <= a.bottom() + px(1.));
            assert!(card.focus.is_focused(w) && card.focus.is_rendered(w));
            assert!(s.camera == Camera::Actual && s.palette.is_none());
            assert_eq!(d.selected.as_ref().map(Id::as_str), Some(TARGET));
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn layout_focus_selected_refuses_a_retired_same_revision_selection(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::Vi, 352., 320.);
    layout_open(&studio, test);
    let item = test.debug_bounds("layout-focus-selected").unwrap();
    studio.update_in(test, |s, _, c| {
        // Retire the exact card after paint without changing revision. The
        // real old Layout row must not focus or reveal the replacement.
        s.document.editable_mut().unwrap().selected = Some(Id::new(PREVIOUS).unwrap());
        c.notify();
    });
    draw(test);
    test.simulate_click(item.center(), Default::default());
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.menu.is_none() && s.layout_trigger.is_focused(w));
        assert_eq!(s.scroll.offset(), Point::default());
        assert!(matches!(s.camera, Camera::Fit));
        assert_eq!(d.selected.as_ref().unwrap().as_str(), PREVIOUS);
        assert!(
            !s.canvas_controls.borrow()[PREVIOUS_ELEMENT]
                .focus
                .is_focused(w)
        );
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn zoom_value_returns_keyboard_focus_to_exact_selected_card_after_real_paging(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::En, 1320., 780.), (Locale::Vi, 352., 320.)] {
        let (studio, test) = mount(cx, locale, width, height);
        let (wire, history, reset) = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let reset = s.navigation.zoom_reset.get().unwrap();
            assert!(w.is_window_active() && reset.is_rendered(w));
            assert!(matches!(s.camera, Camera::Fit));
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                reset.clone(),
            )
        });
        test.update(|w, c| w.focus(&reset, c));
        draw(test);
        test.simulate_keystrokes("pagedown");
        draw(test);
        let before = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(reset.is_focused(w) && s.scroll.offset().y < px(0.));
            assert!(matches!(s.camera, Camera::Fit));
            assert_eq!(d.selected.as_ref().unwrap().as_str(), TARGET);
            assert!(
                !s.flow_bounds().unwrap().contains(
                    &s.canvas_controls.borrow()[TARGET_ELEMENT]
                        .bounds
                        .get()
                        .center()
                ),
                "{locale:?}: exact selected card still lies outside the paged aperture"
            );
            s.scroll.offset()
        });
        test.simulate_keystrokes("ctrl-enter");
        test.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("ctrl-enter").unwrap(),
        });
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let card = &s.canvas_controls.borrow()[TARGET_ELEMENT];
            assert_eq!(d.selected.as_ref().unwrap().as_str(), TARGET);
            assert!(matches!(s.camera, Camera::Fit));
            assert!(
                card.focus.is_focused(w),
                "{locale:?}: A85_INTENDED_STOCK_RED after paging and physical Control+Enter"
            );
            assert_ne!(s.scroll.offset(), before);
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
            let ax: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(ax["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"] == locale.label(super::ZOOM)
                    && node["aria"]["description"]
                        .as_str()
                        .is_some_and(|description| {
                            description.contains('%') && description.contains("Ctrl+Enter")
                        })
            }));
        });
        test.simulate_keystrokes("up");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), PREVIOUS);
            assert!(
                s.canvas_controls.borrow()[PREVIOUS_ELEMENT]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(d.portable_test_wire().unwrap(), wire);
        });
    }
}

#[gpui::test]
fn zoom_handoff_ignores_held_or_unowned_input_and_keeps_enter_for_the_menu(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::Vi, 352., 320.);
    let (reset, layout, wire) = studio.read_with(test, |s, _| {
        (
            s.navigation.zoom_reset.get().unwrap().clone(),
            s.layout_trigger.clone(),
            s.document.editable().unwrap().portable_test_wire().unwrap(),
        )
    });
    let key = gpui::Keystroke::parse("ctrl-enter").unwrap();
    test.update(|w, c| w.focus(&reset, c));
    draw(test);
    test.simulate_event(KeyDownEvent {
        keystroke: key.clone(),
        is_held: true,
        prefer_character_input: false,
    });
    test.simulate_event(gpui::KeyUpEvent { keystroke: key });
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(reset.is_focused(w));
        assert!(matches!(s.camera, Camera::Fit));
    });

    test.update(|w, c| w.focus(&layout, c));
    draw(test);
    test.simulate_keystrokes("ctrl-enter");
    test.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("ctrl-enter").unwrap(),
    });
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(layout.is_focused(w) && s.menu.is_none());
        assert!(matches!(s.camera, Camera::Fit));
    });

    test.update(|w, c| w.focus(&reset, c));
    draw(test);
    reset_from_zoom_menu(&studio, test);
    test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(reset.is_focused(w) && matches!(s.camera, Camera::Actual));
        assert_eq!(s.scroll.offset(), Point::default());
        assert_eq!(d.selected.as_ref().unwrap().as_str(), TARGET);
        assert_eq!(d.portable_test_wire().unwrap(), wire);
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn layout_or_command_search_enters_camera_navigation_and_returns_to_exact_card(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 780.)] {
        let (studio, test) = mount(cx, locale, width, height);
        layout_open(&studio, test);
        test.simulate_keystrokes("enter");
        draw(test);
        let (wire, history, offset, camera, readout) = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let card = &s.canvas_controls.borrow()[TARGET_ELEMENT];
            let readout = s.navigation.zoom_reset.get().unwrap();
            assert!(w.is_window_active() && readout.is_rendered(w));
            assert!(s.menu.is_none() && card.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert!(s.scroll.offset().y < px(0.));
            assert_eq!(d.selected.as_ref().unwrap().as_str(), TARGET);
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                s.scroll.offset(),
                s.camera,
                readout.clone(),
            )
        });

        if locale == Locale::Vi {
            layout_open(&studio, test);
            test.simulate_keystrokes("down");
            draw(test);
            let item = test.debug_bounds("layout-focus-camera-navigation").expect(
                "A86_INTENDED_STOCK_RED: real compact Layout has no Camera navigation action",
            );
            test.update(|w, _| {
                assert!(item.top() >= px(0.) && item.bottom() <= w.viewport_size().height);
                let ax: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(ax["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "MenuItem"
                        && node["aria"]["label"] == "Đặt tiêu điểm vào điều hướng sơ đồ"
                        && node["aria"]["description"]
                            .as_str()
                            .is_some_and(|help| help.contains("Ctrl+Enter"))
                }));
            });
            test.simulate_keystrokes("enter");
        } else {
            // Start with the actual selected card's focus. Command Search is
            // the direct user route, not a test moving focus to the destination.
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("Focus camera navigation");
            draw(test);
            assert!(
                test.debug_bounds("command-active").is_some(),
                "A86_INTENDED_STOCK_RED: actual Command Search has no Camera navigation action"
            );
            test.simulate_keystrokes("enter");
        }
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.menu.is_none() && s.palette.is_none());
            assert!(readout.is_focused(w));
            assert!(s.camera == camera);
            assert_eq!(s.scroll.offset(), offset);
        });
        test.simulate_keystrokes("home pagedown");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(readout.is_focused(w));
            assert_ne!(s.scroll.offset(), offset);
            assert!(
                !s.flow_bounds().unwrap().contains(
                    &s.canvas_controls.borrow()[TARGET_ELEMENT]
                        .bounds
                        .get()
                        .center()
                )
            );
        });
        test.simulate_keystrokes("ctrl-enter");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let card = &s.canvas_controls.borrow()[TARGET_ELEMENT];
            assert!(card.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert!(s.camera == camera);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), TARGET);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn camera_navigation_rejects_a_retired_layout_row_and_never_leaves_steps(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::Vi, 352., 320.);
    layout_open(&studio, test);
    test.simulate_keystrokes("down");
    draw(test);
    let item = test.debug_bounds("layout-focus-camera-navigation").unwrap();
    let (wire, history) = studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        (d.portable_test_wire().unwrap(), d.editor().history_state())
    });
    studio.update_in(test, |s, _, c| {
        // Simulate the existing same-revision selection route retiring the
        // captured Layout receipt while its original row is still painted.
        s.document.editable_mut().unwrap().selected = Some(Id::new(PREVIOUS).unwrap());
        c.notify();
    });
    draw(test);
    test.simulate_click(item.center(), Default::default());
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.menu.is_none() && s.layout_trigger.is_focused(w));
        assert!(!s.navigation.zoom_reset.get().unwrap().is_focused(w));
        assert!(matches!(s.camera, Camera::Fit));
        assert_eq!(s.scroll.offset(), Point::default());
        assert_eq!(d.selected.as_ref().unwrap().as_str(), PREVIOUS);
        assert_eq!(d.portable_test_wire().unwrap(), wire);
        assert_eq!(d.editor().history_state(), history);
    });
    test.simulate_keystrokes("alt-3 ctrl-k");
    test.simulate_input("Đặt tiêu điểm vào điều hướng sơ đồ");
    draw(test);
    assert!(test.debug_bounds("command-active").is_none());
    test.simulate_keystrokes("escape");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(s.palette.is_none() && s.document.editable().unwrap().view == View::Steps);
        assert!(!s.navigation.zoom_reset.get().unwrap().is_focused(w));
    });
}

fn enter_camera_pan_for_whole_fit(
    studio: &Entity<Studio>,
    test: &mut VisualTestContext,
    locale: Locale,
) {
    test.simulate_keystrokes(if locale == Locale::Vi {
        "alt-4 ctrl-0 ctrl-k"
    } else {
        "alt-1 ctrl-0 ctrl-k"
    });
    test.simulate_input(if locale == Locale::Vi {
        "Đặt tiêu điểm vào điều hướng sơ đồ"
    } else {
        "Focus camera navigation"
    });
    draw(test);
    assert!(test.debug_bounds("command-active").is_some());
    test.simulate_keystrokes("enter");
    draw(test);
    test.simulate_keystrokes("end");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(s.menu.is_none() && s.palette.is_none());
        assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
        assert!(matches!(s.camera, Camera::Actual));
        assert!(
            s.scroll.offset() != Point::default(),
            "SETUP: actual Home/End panned"
        );
        assert_eq!(
            s.document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str(),
            TARGET
        );
    });
}

/// Enter on the percentage opens its menu, whose fourth choice is 100%.
fn reset_from_zoom_menu(studio: &Entity<Studio>, test: &mut VisualTestContext) {
    test.simulate_keystrokes("enter");
    test.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    draw(test);
    assert!(studio.read_with(test, |s, _| s.menu == Some(Menu::Zoom)));
    test.simulate_keystrokes("home down down down enter");
    draw(test);
}

fn choose_whole_workflow_fit(studio: &Entity<Studio>, test: &mut VisualTestContext) {
    super::choose_zoom(test, "view.fit");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        // On the button of Fit, or on the percentage where the menu has it.
        assert!(s.menu.is_none() && s.camera_focus.contains_focused(w, c));
        assert!(matches!(s.camera, Camera::Fit));
        assert_eq!(s.scroll.offset(), Point::default());
    });
}

#[gpui::test]
fn whole_workflow_fit_can_return_to_the_exact_pre_fit_panned_view(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::En, 1320., 780.), (Locale::Vi, 304., 360.)] {
        let (studio, test) = mount(cx, locale, width, height);
        enter_camera_pan_for_whole_fit(&studio, test, locale);
        let (before, wire, history) = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            let viewport = s.flow_bounds().unwrap();
            assert_eq!(viewport.size.width < px(320.), locale == Locale::Vi);
            (
                s.camera_pose(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
            )
        });
        choose_whole_workflow_fit(&studio, test);
        let first = studio.read_with(test, |s, c| {
            let restore = s.navigation.fit_return.borrow().clone().expect(
                "A87_INTENDED_STOCK_RED: camera Fit moved the workflow but offered no exact Return",
            );
            assert!(restore.before == before && s.fit_return_is_current(&restore, c));
            restore
        });

        // A repeated whole Fit is a real user action; it should keep the
        // useful pose but issue fresh paint authority, not a stuck click.
        choose_whole_workflow_fit(&studio, test);
        studio.read_with(test, |s, c| {
            let current = s.navigation.fit_return.borrow().clone().unwrap();
            assert!(!Rc::ptr_eq(&current, &first));
            assert!(current.before == before && s.fit_return_is_current(&current, c));
        });

        if locale == Locale::Vi {
            // Without the rail even this window has room for the button. The
            // command must work beside it.
            let back = test.debug_bounds("view.return-from-local-fit").unwrap();
            assert!(back.left() >= px(0.) && back.right() <= px(width));
            test.simulate_keystrokes("ctrl-k");
            test.simulate_input("Về góc nhìn trước");
            draw(test);
            assert!(test.debug_bounds("command-active").is_some());
            test.simulate_keystrokes("enter");
        } else {
            let rect = test.debug_bounds("view.return-from-local-fit").unwrap();
            test.update(|w, _| {
                assert!(rect.left() >= px(0.) && rect.right() <= w.viewport_size().width);
            });
            test.simulate_click(rect.center(), Default::default());
        }
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.camera_pose() == before);
            assert!(s.menu.is_none() && s.palette.is_none());
            // A press on Return moves no focus: it stays where Fit was chosen.
            assert!(s.camera_focus.contains_focused(w, c));
            assert!(s.navigation.fit_return.borrow().is_none());
            assert_eq!(d.selected.as_ref().unwrap().as_str(), TARGET);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn whole_workflow_fit_return_refuses_retired_pose_after_explicit_one_to_one(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, 1320., 780.);
    enter_camera_pan_for_whole_fit(&studio, test, Locale::En);
    choose_whole_workflow_fit(&studio, test);
    let old = studio.read_with(test, |s, _| {
        s.navigation.fit_return.borrow().clone().unwrap()
    });

    // Re-enter via the real user route and take 100% from the menu. A retired painted callback cannot restore.
    test.simulate_keystrokes("ctrl-k");
    test.simulate_input("Focus camera navigation");
    draw(test);
    test.simulate_keystrokes("enter");
    draw(test);
    reset_from_zoom_menu(&studio, test);
    assert!(test.debug_bounds("view.return-from-local-fit").is_none());
    let (pose, wire, history) = test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
        assert!(s.navigation.fit_return.borrow().is_none());
        assert!(matches!(s.camera, Camera::Actual));
        assert_eq!(s.scroll.offset(), Point::default());
        assert!(s.camera_pose() != old.before);
        (
            s.camera_pose(),
            d.portable_test_wire().unwrap(),
            d.editor().history_state(),
        )
    });
    studio.update_in(test, |s, w, c| s.return_from_local_fit(&old, w, c));
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.camera_pose() == pose);
        assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
        assert_eq!(d.selected.as_ref().unwrap().as_str(), TARGET);
        assert_eq!(d.portable_test_wire().unwrap(), wire);
        assert_eq!(d.editor().history_state(), history);
    });
}

#[gpui::test]
fn overview_exploration_can_return_to_the_exact_original_selected_step(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, test) = mount(cx, locale, 1640., 900.);
        test.simulate_keystrokes(if locale == Locale::En {
            "alt-1 ctrl-0"
        } else {
            "alt-4 ctrl-0"
        });
        draw(test);
        layout_open(&studio, test);
        test.simulate_keystrokes("enter");
        draw(test);
        let (origin, focus, wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let card = &s.canvas_controls.borrow()[TARGET_ELEMENT];
            assert!(w.is_window_active() && card.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert!(matches!(s.camera, Camera::Actual) && s.scroll.offset() != Point::default());
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), TARGET);
            (
                s.camera_pose(),
                card.focus.clone(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });

        let toggle = test.debug_bounds("flowchart-overview-toggle").unwrap();
        test.simulate_click(toggle.center(), Default::default());
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_some());
        test.simulate_keystrokes("home");
        draw(test);
        let away = test.update(|w, c| {
            let s = studio.read(c);
            assert!(w.is_window_active() && !focus.is_focused(w));
            assert!(
                !s.flow_bounds().unwrap().contains(
                    &s.canvas_controls.borrow()[TARGET_ELEMENT]
                        .bounds
                        .get()
                        .center()
                )
            );
            assert!(s.camera_pose() != origin && s.camera == origin.camera);
            s.camera_pose()
        });
        assert!(test.debug_bounds("flowchart-overview-reveal").is_some());
        let back = test.debug_bounds("flowchart-overview-back").expect(
            "A88_INTENDED_STOCK_RED: live Overview panned away but has no exact Back to selected step"
        );
        assert!(away != origin && !back.is_empty());
        if locale == Locale::En {
            test.simulate_click(back.center(), Default::default());
        } else {
            test.simulate_keystrokes("ctrl-enter");
        }
        draw(test);
        assert!(test.debug_bounds("flowchart-overview-map").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.camera_pose() == origin && focus.is_focused(w));
            assert!(
                s.flow_bounds().unwrap().contains(
                    &s.canvas_controls.borrow()[TARGET_ELEMENT]
                        .bounds
                        .get()
                        .center()
                )
            );
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), TARGET);
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

fn mount_far_horizontal_camera(
    cx: &mut TestAppContext,
    locale: Locale,
) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, test) = mount(cx, locale, 1640., 900.);
    test.simulate_keystrokes("alt-4 ctrl-0 home");
    draw(test);
    test.simulate_keystrokes("ctrl-k");
    test.simulate_input(if locale == Locale::Vi {
        "Đặt tiêu điểm vào điều hướng sơ đồ"
    } else {
        "Focus camera navigation"
    });
    draw(test);
    assert!(test.debug_bounds("command-active").is_some());
    test.simulate_keystrokes("enter");
    draw(test);
    test.simulate_keystrokes("end");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let aperture = s.flow_bounds().unwrap();
        let first = &s.canvas_controls.borrow()["node-outer-if"];
        let max = s.scroll.max_offset();
        assert!(w.is_window_active() && !s.workbench.focus);
        assert!(matches!(s.camera, Camera::Actual));
        assert!(s.menu.is_none() && s.palette.is_none());
        assert!(s.navigation.zoom_reset.get().unwrap().is_focused(w));
        assert_eq!(draft.editor().orientation(), Orientation::Horizontal);
        assert!(max.x > px(0.) && (s.scroll.offset().x + max.x).abs() <= px(0.02));
        assert!(!aperture.contains(&first.bounds.get().center()));
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "outer-if");
    });
    (studio, test)
}

fn enter_focus_from_the_actual_bar(studio: &Entity<Studio>, test: &mut VisualTestContext) {
    test.update(|w, c| {
        let handle = studio.read(c).file_trigger.clone();
        assert!(
            handle.is_rendered(w),
            "SETUP: actual Panels and settings trigger is mounted"
        );
        w.focus(&handle, c);
    });
    test.simulate_keystrokes("ctrl-alt-f");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        assert!(s.workbench.focus && s.focus.is_focused(w));
        assert!(s.menu.is_none() && s.palette.is_none());
        assert!(matches!(s.camera, Camera::Actual));
    });
}

#[gpui::test]
fn focus_mode_escape_recovers_the_exact_panned_camera_after_real_aperture_clamp(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, test) = mount_far_horizontal_camera(cx, locale);
        let (before, viewport, extent, wire, history) = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                s.camera_pose(),
                s.flow_bounds().unwrap(),
                s.navigation.extent.get(),
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });

        enter_focus_from_the_actual_bar(&studio, test);
        let clamped = studio.read_with(test, |s, _| {
            let expanded = s.flow_bounds().unwrap();
            let pose = s.camera_pose();
            assert!(
                expanded.size.width > viewport.size.width,
                "{locale:?}: SETUP Focus Mode must actually widen the mounted aperture"
            );
            assert_eq!(s.navigation.extent.get(), extent);
            assert!(
                pose.offset.x > before.offset.x && pose.camera == before.camera,
                "{locale:?}: SETUP actual Focus aperture did not clamp the old far-right pose"
            );
            assert!((pose.offset.x + s.scroll.max_offset().x).abs() <= px(0.02));
            pose
        });

        test.simulate_keystrokes("escape");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(!s.workbench.focus && s.file_trigger.is_focused(w));
            assert!(s.menu.is_none() && s.palette.is_none() && w.is_window_active());
            assert_eq!(s.flow_bounds(), Some(viewport));
            assert_eq!(s.navigation.extent.get(), extent);
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "outer-if");
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(
                s.camera_pose() == before,
                "{locale:?}: A89_INTENDED_STOCK_RED: Focus Mode widened and clamped the Camera; Escape did not restore the prior exact pose"
            );
            assert!(s.camera_pose() != clamped);
        });
    }
}

#[gpui::test]
fn camera_steering_during_focus_mode_wins_when_returning_to_normal_docks(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount_far_horizontal_camera(cx, Locale::En);
    let (before, wire, history) = studio.read_with(test, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            s.camera_pose(),
            draft.portable_test_wire().unwrap(),
            draft.editor().history_state(),
        )
    });
    enter_focus_from_the_actual_bar(&studio, test);
    test.simulate_keystrokes("ctrl-k");
    test.simulate_input("Focus camera navigation");
    draw(test);
    assert!(test.debug_bounds("command-active").is_some());
    test.simulate_keystrokes("enter");
    draw(test);
    test.simulate_keystrokes("home");
    draw(test);
    let steered = test.update(|w, c| {
        let s = studio.read(c);
        let pose = s.camera_pose();
        assert!(s.workbench.focus && s.navigation.zoom_reset.get().unwrap().is_focused(w));
        assert!(pose != before && pose.camera == before.camera);
        assert_eq!(pose.offset.x, px(0.));
        pose
    });
    test.simulate_keystrokes("escape");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert!(!s.workbench.focus && s.file_trigger.is_focused(w));
        assert!(s.camera_pose() == steered);
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "outer-if");
        assert_eq!(draft.portable_test_wire().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
    });
}

#[gpui::test]
fn focus_mode_distinguishes_clamped_wheel_input_from_real_camera_steering(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, control_wheel) in [(Locale::En, false), (Locale::Vi, true)] {
        let (studio, test) = mount_far_horizontal_camera(cx, locale);
        let wheel = |test: &mut VisualTestContext, delta, modifiers| {
            let position = studio.read_with(test, |s, _| s.flow_bounds().unwrap().center());
            test.simulate_event(gpui::ScrollEvent {
                position,
                delta: gpui::ScrollDelta::Pixels(delta),
                modifiers,
                ..Default::default()
            });
            draw(test);
        };
        if control_wheel {
            // Use the real resizable shell at a narrower viewport and reach
            // manual maximum with the public Ctrl+wheel gesture.
            test.simulate_resize(size(px(1024.), px(768.)));
            draw(test);
            for _ in 0..10 {
                wheel(test, point(px(0.), px(40.)), gpui::Modifiers::control());
            }
            test.simulate_keystrokes("end");
            draw(test);
        }
        let (before, viewport, wire, history) = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            let pose = s.camera_pose();
            assert!((pose.offset.x + s.scroll.max_offset().x).abs() <= px(0.02));
            assert!(!control_wheel || pose.camera == Camera::Manual(MAX));
            (
                pose,
                s.flow_bounds().unwrap(),
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
            )
        });
        let enter_focus = |test: &mut VisualTestContext| {
            test.update(|w, c| {
                let trigger = studio.read(c).file_trigger.clone();
                assert!(trigger.is_rendered(w));
                w.focus(&trigger, c);
            });
            test.simulate_keystrokes("ctrl-alt-f");
            draw(test);
            studio.read_with(test, |s, _| {
                let pose = s.camera_pose();
                assert!(
                    s.workbench.focus && s.flow_bounds().unwrap().size.width > viewport.size.width
                );
                assert!(pose.offset.x > before.offset.x && pose.camera == before.camera);
                assert!((pose.offset.x + s.scroll.max_offset().x).abs() <= px(0.02));
                pose
            })
        };
        let clamped = enter_focus(test);
        if control_wheel {
            wheel(test, point(px(0.), px(40.)), gpui::Modifiers::control());
        } else {
            wheel(test, point(px(-4096.), px(0.)), Default::default());
        }
        assert!(studio.read_with(test, |s, _| s.camera_pose()) == clamped);
        test.simulate_keystrokes("escape");
        draw(test);
        assert!(
            studio.read_with(test, |s, _| s.camera_pose()) == before,
            "{locale:?}: CLAMPED_WHEEL_DROPPED_FOCUS_CAMERA_RETURN"
        );

        let clamped = enter_focus(test);
        wheel(test, point(px(60.), px(0.)), Default::default());
        assert!(studio.read_with(test, |s, _| s.scroll.offset().x) > clamped.offset.x);
        // Even steering away and back to exactly the same clamp is a
        // newer user operation. Escape must not resurrect the old position.
        wheel(test, point(px(-4096.), px(0.)), Default::default());
        assert!(studio.read_with(test, |s, _| s.camera_pose()) == clamped);
        test.simulate_keystrokes("escape");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(!s.workbench.focus && s.file_trigger.is_focused(w));
            assert_eq!(s.flow_bounds(), Some(viewport));
            assert!(s.camera_pose() == clamped);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "outer-if");
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn delete_preserves_the_visible_edit_point_on_the_same_sequence_survivor(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    // Tail content gives the same-sequence survivor room on both sides
    // of the old edit point; the prior last-document fixture clamped and
    // already preserved the center on stock.
    let (studio, test) = mount_with_trailing_root_steps(cx, Locale::En, 1320., 780., 27);
    test.update(|w, c| {
        let s = studio.read(c);
        let viewport = s.flow_bounds().unwrap();
        let controls = s.canvas_controls.borrow();
        let target = &controls[TARGET_ELEMENT];
        let offset = s.scroll.offset();
        s.scroll.set_offset(point(
            offset.x,
            offset.y + viewport.center().y - target.bounds.get().center().y,
        ));
        let focus = target.focus.clone();
        drop(controls);
        w.focus(&focus, c);
    });
    draw(test);
    let (viewport, edit_point, camera, undo) = test.update(|_, c| {
        let s = studio.read(c);
        let viewport = s.flow_bounds().unwrap();
        let controls = s.canvas_controls.borrow();
        let deleted = controls[TARGET_ELEMENT].bounds.get().center();
        let previous = controls[PREVIOUS_ELEMENT].bounds.get().center();
        assert!(viewport.contains(&deleted) && viewport.contains(&previous));
        assert!((f32::from(deleted.y - previous.y)).abs() > 1.);
        (
            viewport,
            deleted,
            s.camera,
            s.document.editable().unwrap().editor().undo_depth(),
        )
    });
    test.simulate_keystrokes("delete");
    draw(test);
    test.update(|w, c| w.simulate_next_frame(c));
    draw(test);
    test.update(|w, c| w.simulate_next_frame(c));
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let controls = s.canvas_controls.borrow();
        let survivor = &controls[PREVIOUS_ELEMENT];
        assert_eq!(s.flow_bounds(), Some(viewport));
        assert!(draft.view == View::Flowchart && s.camera == camera);
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), PREVIOUS);
        assert_eq!(draft.editor().undo_depth(), undo + 1);
        assert!(survivor.focus.is_focused(w) && survivor.focus.is_rendered(w));
        assert!(
            f32::from(survivor.bounds.get().center().y - edit_point.y).abs() <= 1.,
            "DELETE_FLOWCHART_EDIT_POINT_DRIFTED: old={edit_point:?} new={:?} offset={:?}",
            survivor.bounds.get().center(),
            s.scroll.offset()
        );
    });
}

#[gpui::test]
fn insert_keeps_the_actual_flowchart_gap_and_new_card_in_view(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount_with_trailing_root_steps(cx, Locale::En, 1320., 780., 27);
    let key = test.update(|_, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let key = draft.target_after_selection().key();
        let viewport = s.flow_bounds().unwrap();
        let gap = s.canvas_controls.borrow()[&key].bounds.get();
        let offset = s.scroll.offset();
        s.scroll.set_offset(point(
            offset.x,
            offset.y + viewport.bottom() - px(4.) - gap.bottom(),
        ));
        key
    });
    draw(test);
    let (viewport, gap, focus, camera, depth) = test.update(|_, c| {
        let s = studio.read(c);
        let controls = s.canvas_controls.borrow();
        let gap = &controls[&key];
        let viewport = s.flow_bounds().unwrap();
        let bounds = gap.bounds.get();
        assert!(viewport.contains(&bounds.center()));
        assert!(
            (f32::from(viewport.bottom() - bounds.bottom()) - 4.).abs() <= 1.,
            "expected the authored gap four DIPs above the edge: gap={bounds:?}, viewport={viewport:?}"
        );
        (
            viewport,
            bounds,
            gap.focus.clone(),
            s.camera,
            s.document.editable().unwrap().editor().undo_depth(),
        )
    });

    test.simulate_click(gap.center(), Default::default());
    draw(test);
    assert!(studio.read_with(test, |s, _| s.picker.is_some()));
    test.simulate_keystrokes("l o g enter x enter");
    draw(test);
    for _ in 0..2 {
        test.update(|w, c| w.simulate_next_frame(c));
        draw(test);
    }
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert!(s.no_open_form());
        assert_eq!(s.flow_bounds(), Some(viewport));
        assert!(draft.view == View::Flowchart && s.camera == camera);
        assert_eq!(draft.editor().undo_depth(), depth + 1);
        let id = draft.selected.as_ref().unwrap();
        assert_ne!(id.as_str(), TARGET);
        let controls = s.canvas_controls.borrow();
        let current_gap = &controls[&key];
        let inserted = &controls[&format!("node-{}", id.as_str())];
        assert_eq!(current_gap.focus, focus);
        assert!(focus.is_focused(w) && focus.is_rendered(w));
        assert!(viewport.contains(&current_gap.bounds.get().center()));
        assert!(
            inserted.bounds.get().bottom() <= viewport.bottom() + px(1.),
            "INSERT_FLOWCHART_EDIT_POINT_CLIPPED: {:?} {viewport:?} {:?}",
            inserted.bounds.get(),
            s.scroll.offset()
        );
    });
}
