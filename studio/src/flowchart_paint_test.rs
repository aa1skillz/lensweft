use super::{Camera, Document, Draft, Kind, Locale, Studio, View, ZoomOut, bind_keys};
use gpui::{TestAppContext, VisualTestContext, point, px, size};
use lensweft_editor::{
    Action, EditorSession, Id, Node, Orientation, WorkflowDocument, workflow::WorkflowDraft,
};

#[gpui::test]
fn flowchart_merge_port_stays_readable_and_centered_at_minimum_zoom(cx: &mut TestAppContext) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, orientation, width, height, keys) in [
        (
            Locale::En,
            Orientation::Vertical,
            960.,
            540.,
            "alt-1 ctrl-0",
        ),
        (
            Locale::Vi,
            Orientation::Horizontal,
            352.,
            320.,
            "alt-2 ctrl-0",
        ),
    ] {
        let node_id = Id::new("join-origin").unwrap();
        let action = |id: &str| Node::Action {
            id: Id::new(id).unwrap(),
            action: Action::Log {
                message: "Authored branch fixture".into(),
            },
        };
        let fixture = WorkflowDocument::new(
            Id::new("one-flowchart-merge").unwrap(),
            0,
            vec![
                Node::If {
                    id: Id::new("choose-path").unwrap(),
                    condition: true,
                    then_body: vec![action("join-origin")],
                    else_body: vec![action("other-path")],
                },
                action("continues-after-merge"),
            ],
        )
        .unwrap();
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        studio.update_in(test, |s, w, c| {
            let mut draft =
                Draft::new(WorkflowDraft::new("One merge", EditorSession::new(fixture)));
            draft.selected = Some(node_id.clone());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_keystrokes(keys);
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        let measure = |test: &mut VisualTestContext, scale: f32| {
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            let port = test
                .debug_bounds("flowchart-merge-port")
                .expect("SETUP: one mounted merge port");
            test.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().orientation(), orientation);
                assert!(d.view == View::Flowchart);
                assert_eq!(d.selected.as_ref(), Some(&node_id));
                let graph = s.flow_graph(d);
                let center = |origin: (f32, f32), extent: (f32, f32)| {
                    point(
                        px((origin.0 + extent.0 / 2.) * scale),
                        px((origin.1 + extent.1 / 2.) * scale),
                    )
                };
                let join = graph
                    .items
                    .iter()
                    .find(|item| matches!(item.kind, Kind::Join))
                    .unwrap();
                let card = graph
                    .items
                    .iter()
                    .find(|item| matches!(&item.kind, Kind::Node(node, _) if node.id() == &node_id))
                    .unwrap();
                let painted_card = s.canvas_controls.borrow()["node-join-origin"].bounds.get();
                let expected = painted_card.center() + center(join.origin, join.size)
                    - center(card.origin, card.size);
                assert!(
                    f32::from(port.center().x - expected.x).abs() <= 1.
                        && f32::from(port.center().y - expected.y).abs() <= 1.,
                    "MERGE_PAINT_CENTER_MOVED: {locale:?} expected {expected:?}, got {port:?}",
                );
            });
            port
        };
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == Camera::Actual);
            (d.workflow_bytes(), d.editor().history_state())
        });
        let normal = measure(test, 1.);
        assert!(
            f32::from(normal.size.width - px(8.)).abs() <= 0.05
                && f32::from(normal.size.height - px(8.)).abs() <= 0.05
        );
        for _ in 0..8 {
            test.dispatch_action(ZoomOut);
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
        }
        let small = measure(test, 0.4);
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == Camera::Manual(0.4));
            assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            assert_eq!(d.editor().undo_depth(), 0);
        });
        assert!(
            small.size.width >= px(5.95) && small.size.height >= px(5.95),
            "FLOWCHART_MERGE_PORT_SHRANK_BELOW_PAINT_FLOOR ({locale:?}): {small:?}",
        );
    }
}

#[gpui::test]
fn r4_large_flowchart_culls_offscreen_route_paint_without_losing_keyboard_navigation(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width, height, keys) in [
        (Locale::En, 1440., 900., "alt-1 ctrl-0"),
        (Locale::Vi, 640., 430., "alt-2 ctrl-0"),
    ] {
        let step = |i| Node::Action {
            id: Id::new(&format!("large-route-{i:03}")).unwrap(),
            action: Action::Log {
                message: "Synthetic route".into(),
            },
        };
        let fixture = WorkflowDocument::new(
            Id::new("large-route-clip").unwrap(),
            0,
            vec![Node::If {
                id: Id::new("large-route-controller").unwrap(),
                condition: true,
                then_body: (0..84).map(step).collect(),
                else_body: (84..96).map(step).collect(),
            }],
        )
        .unwrap();
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                    "Large route fixture",
                    EditorSession::new(fixture),
                )))),
                "Fixture",
                w,
                c,
            );
            w.activate_window();
        });
        test.simulate_keystrokes(keys);
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                s.scroll.offset(),
            )
        });
        let first = super::flowchart_paint::last_paint();
        assert!(
            first.total > 96 && first.submitted > 0 && first.submitted * 2 < first.total,
            "native clipped paint must skip most of the real large graph: {locale:?} {first:?}"
        );
        test.simulate_keystrokes("end");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(d.view == View::Flowchart && s.camera == Camera::Actual);
            let tail = Id::new("large-route-095").unwrap();
            assert_eq!(d.selected.as_ref(), Some(&tail));
            let controls = s.canvas_controls.borrow();
            let card = &controls["node-large-route-095"];
            assert!(card.focus.is_focused(w));
            assert!(s.scroll.bounds().contains(&card.bounds.get().center()));
            assert_ne!(s.scroll.offset(), before.2);
            assert_eq!(
                (d.workflow_bytes(), d.editor().history_state()),
                (before.0.clone(), before.1)
            );
        });
        let last = super::flowchart_paint::last_paint();
        assert_eq!(first.total, last.total);
        assert!(
            last.submitted > 0 && last.submitted * 2 < last.total,
            "new visible route paint still culled after exact keyboard reveal: {locale:?} {last:?}"
        );
    }
}

#[gpui::test]
fn r4_readable_zoom_switches_card_detail_without_losing_real_selection(cx: &mut TestAppContext) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width, height, keys) in [
        (Locale::En, 1440., 900., "alt-1 ctrl-0"),
        (Locale::Vi, 640., 430., "alt-2 ctrl-0"),
    ] {
        let id = Id::new("lod-selected").unwrap();
        let fixture = WorkflowDocument::new(
            Id::new("lod-flow").unwrap(),
            0,
            vec![Node::If {
                id: Id::new("lod-controller").unwrap(),
                condition: true,
                then_body: vec![Node::Action {
                    id: id.clone(),
                    action: Action::Log {
                        message: "Authored route detail".into(),
                    },
                }],
                else_body: vec![],
            }],
        )
        .unwrap();
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            let mut draft = Draft::new(WorkflowDraft::new(
                "LOD fixture",
                EditorSession::new(fixture),
            ));
            draft.selected = Some(id.clone());
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_keystrokes(keys);
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().history_state())
        });
        assert!(test.debug_bounds("flowchart-title-lod-selected").is_some());
        assert!(test.debug_bounds("flowchart-detail-lod-selected").is_some());
        for _ in 0..8 {
            test.dispatch_action(ZoomOut);
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
        }
        assert!(test.debug_bounds("flowchart-title-lod-selected").is_some());
        assert!(test.debug_bounds("flowchart-detail-lod-selected").is_none());
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == Camera::Manual(0.4));
            assert_eq!(d.selected.as_ref(), Some(&id));
            assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
        });
        test.simulate_keystrokes("ctrl-0");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("flowchart-title-lod-selected").is_some());
        assert!(test.debug_bounds("flowchart-detail-lod-selected").is_some());
    }
}

#[gpui::test]
fn r4_designer_icons_match_exact_catalog_and_authored_numbering_in_nested_flow(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    for (locale, width, height) in [(Locale::En, 1440., 900.), (Locale::Vi, 640., 430.)] {
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
        else {
            panic!("editable fixture")
        };
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        let before = studio.update_in(test, |s, w, c| {
            let mut d = Draft::new(workflow);
            d.selected = Some(Id::new("replace").unwrap());
            let before = (d.workflow_bytes(), d.editor().history_state());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(d)), "Fixture", w, c);
            w.activate_window();
            before
        });
        test.simulate_keystrokes("alt-1 ctrl-0");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        let before_number = test.debug_bounds("flowchart-number-replace-1").unwrap();
        assert!(before_number.size.width > px(0.));
        assert!(test.debug_bounds("flowchart-number-review-2").is_some());
        assert!(test.debug_bounds("flowchart-number-trim-3").is_some());
        assert!(test.debug_bounds("flowchart-number-sanitize-4").is_some());
        assert!(
            test.debug_bounds("designer-glyph-replace-replace.svg")
                .is_some()
        );
        assert!(test.debug_bounds("designer-glyph-trim-trim.svg").is_some());
        // Reuse the actual same registered glyph in the row renderer, without
        // introducing duplicate ordinal columns or changing selection.
        test.simulate_keystrokes("alt-3");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("steps-number-trim").is_some());
        let detail = test.debug_bounds("steps-detail-replace").unwrap();
        let title = test.debug_bounds("steps-title-replace").unwrap();
        // What a step does follows its name.
        assert!(title.right() <= detail.left() && detail.left() - title.right() <= px(16.));
        assert!(test.debug_bounds("designer-glyph-trim-trim.svg").is_some());
        assert!(test.debug_bounds("flowchart-number-trim-3").is_none());
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref(), Some(&Id::new("replace").unwrap()));
            assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
        });
    }
}

#[gpui::test]
fn r4_native_grid_is_clipped_to_actual_flowchart_aperture_and_absent_from_steps(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    for (locale, width, height) in [(Locale::En, 1440., 900.), (Locale::Vi, 640., 430.)] {
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
        else {
            panic!("editable")
        };
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        let before = studio.update_in(test, |s, w, c| {
            let mut d = Draft::new(workflow);
            d.selected = Some(Id::new("replace").unwrap());
            let wire = (d.workflow_bytes(), d.editor().history_state());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(d)), "Fixture", w, c);
            w.activate_window();
            wire
        });
        test.simulate_keystrokes("alt-1 ctrl-0");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        let grid = test
            .debug_bounds("r4-flowchart-grid")
            .expect("actual native canvas grid");
        let footer = test.debug_bounds("designer-camera-strip").unwrap();
        let card = studio.read_with(test, |s, _| {
            assert_eq!(grid, s.scroll.bounds());
            // The canvas goes on behind its buttons.
            assert!(grid.contains(&footer.center()));
            s.canvas_controls.borrow()["node-replace"].bounds.get()
        });
        // Background does not intercept the actual card pointer target.
        test.simulate_click(card.center(), Default::default());
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref(), Some(&Id::new("replace").unwrap()));
            assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
        });
        // Explicit view switch keeps the native list clear of the dotted canvas.
        test.simulate_keystrokes("escape alt-3");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("r4-flowchart-grid").is_none());
        studio.read_with(test, |s, _| {
            assert!(s.document.editable().unwrap().view == View::Steps)
        });
    }
}

#[gpui::test]
fn r4_flowchart_selection_chrome_is_real_inset_and_follows_exact_authored_node(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    for (locale, width, height) in [(Locale::En, 1440., 900.), (Locale::Vi, 640., 430.)] {
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/typed-provenance.lwflow")).unwrap()
        else {
            panic!("editable")
        };
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        let before = studio.update_in(test, |s, w, c| {
            let mut d = Draft::new(workflow);
            d.selected = Some(Id::new("replace").unwrap());
            let wire = (d.workflow_bytes(), d.editor().history_state());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(d)), "Fixture", w, c);
            w.activate_window();
            wire
        });
        test.simulate_keystrokes("alt-1 ctrl-0 home");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        let ring = test.debug_bounds("flowchart-selection-replace").unwrap();
        let data = test
            .debug_bounds("flowchart-node-output-replace")
            .or_else(|| test.debug_bounds("flowchart-detail-replace"))
            .unwrap();
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"].bounds.get()
        });
        // The height follows the number of authored rows inside the border.
        assert_eq!(card.size.width, px(270.));
        assert!((card.size.height - data.size.height - px(45.)).abs() < px(2.));
        // The ring surrounds the card, so its border can show the run state
        // and selecting a step never moves its text.
        assert!(ring.left() < card.left() && ring.right() > card.right());
        assert!(ring.top() < card.top() && ring.bottom() > card.bottom());
        assert!(data.top() > card.top() && data.bottom() < card.bottom());
        assert!(test.debug_bounds("flowchart-selection-sanitize").is_none());
        test.simulate_keystrokes("end");
        test.run_until_parked();
        test.update(|w, c| {
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
        assert!(test.debug_bounds("flowchart-selection-replace").is_none());
        assert!(test.debug_bounds("flowchart-selection-sanitize").is_some());
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref(), Some(&Id::new("sanitize").unwrap()));
            assert!(
                s.canvas_controls.borrow()["node-sanitize"]
                    .focus
                    .is_focused(w)
            );
            assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
        });
        for _ in 0..8 {
            test.dispatch_action(ZoomOut);
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
        }
        assert!(test.debug_bounds("flowchart-selection-sanitize").is_some());
        test.simulate_keystrokes("alt-3");
        test.run_until_parked();
        test.update(|w, c| w.draw(c).clear(c));
        assert!(test.debug_bounds("flowchart-selection-sanitize").is_none());
    }
}

#[gpui::test]
fn branch_names_stay_clear_of_every_wire_card_and_insertion_control(cx: &mut TestAppContext) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, orientation) in [
        (Locale::En, Orientation::Vertical),
        (Locale::Vi, Orientation::Vertical),
        (Locale::En, Orientation::Horizontal),
        (Locale::Vi, Orientation::Horizontal),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::sample())),
                "Fixture",
                w,
                c,
            );
            w.activate_window();
        });
        test.simulate_keystrokes(if orientation == Orientation::Vertical {
            "alt-1"
        } else {
            "alt-2"
        });
        for zoom in [1., 0.75, 0.5, 0.4] {
            studio.update(test, |s, c| {
                s.camera = Camera::Manual(zoom);
                c.notify();
            });
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            let names = ["flowchart-branch-then", "flowchart-branch-else"]
                .map(|id| test.debug_bounds(id).expect(id));
            test.update(|_, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(d.editor().orientation(), orientation);
                let graph = s.flow_graph(d);
                let accepted = Id::new("accepted").unwrap();
                let card = graph
                    .items
                    .iter()
                    .find(
                        |item| matches!(&item.kind, Kind::Node(node, _) if node.id() == &accepted),
                    )
                    .unwrap();
                let controls = s.canvas_controls.borrow();
                let zero = controls["node-accepted"].bounds.get().center()
                    - point(
                        px((card.origin.0 + card.size.0 / 2.) * zoom),
                        px((card.origin.1 + card.size.1 / 2.) * zoom),
                    );
                for (arm, name) in names.iter().enumerate() {
                    let at = format!("{locale:?} {orientation:?} {zoom} arm {arm} {name:?}");
                    assert!(
                        name.size.width > px(0.) && name.size.height >= px(11.),
                        "{at}"
                    );
                    for ((x1, y1), (x2, y2)) in
                        graph.segments.iter().map(|line| (&line.from, &line.to))
                    {
                        let (left, right) = (x1.min(*x2) * zoom - 1., x1.max(*x2) * zoom + 1.);
                        let (top, bottom) = (y1.min(*y2) * zoom - 1., y1.max(*y2) * zoom + 1.);
                        let wire = gpui::Bounds::from_corners(
                            zero + point(px(left), px(top)),
                            zero + point(px(right), px(bottom)),
                        );
                        assert!(!name.intersects(&wire), "wire {wire:?} under {at}");
                    }
                    for (key, control) in controls.iter() {
                        let bounds = control.bounds.get();
                        assert!(!name.intersects(&bounds), "{key} {bounds:?} under {at}");
                    }
                }
                assert!(!names[0].intersects(&names[1]));
            });
        }
    }
}

#[gpui::test]
fn dots_stay_with_the_steps_and_plus_buttons_stay_clear_of_the_cards(cx: &mut TestAppContext) {
    cx.update(|app| {
        crate::ui::init_studio_kit(app);
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (orientation, width, height) in [
        (Orientation::Vertical, 1440., 900.),
        (Orientation::Horizontal, 1440., 900.),
        (Orientation::Vertical, 640., 430.),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.update(|w, _| w.activate_window());
        test.simulate_keystrokes(if orientation == Orientation::Vertical {
            "alt-1"
        } else {
            "alt-2"
        });
        for zoom in [2., 1., 0.8, 0.75, 0.6, 0.4] {
            for scroll in [point(px(0.), px(0.)), point(px(-31.), px(-57.))] {
                studio.update(test, |s, c| {
                    s.camera = Camera::Manual(zoom);
                    s.scroll.set_offset(scroll);
                    c.notify();
                });
                test.run_until_parked();
                test.update(|w, c| w.draw(c).clear(c));
                let at = format!("{orientation:?} {width} {zoom} {scroll:?}");
                test.update(|_, c| {
                    let s = studio.read(c);
                    let graph = s.flow_graph(s.document.editable().unwrap());
                    let controls = s.canvas_controls.borrow();
                    let intake = Id::new("intake").unwrap();
                    let card = graph
                        .items
                        .iter()
                        .find(|item| matches!(&item.kind, Kind::Node(node, _) if node.id() == &intake))
                        .unwrap();
                    let start = controls["node-intake"].bounds.get().center()
                        - point(
                            px((card.origin.0 + card.size.0 / 2.) * zoom),
                            px((card.origin.1 + card.size.1 / 2.) * zoom),
                        );
                    match super::flowchart_paint::last_dots() {
                        Some((dots, drawn)) => {
                            assert!(zoom > 0.45 && drawn > 0, "{at}");
                            assert!((dots.x - start.x).abs() < px(0.6), "{at} {dots:?} {start:?}");
                            assert!((dots.y - start.y).abs() < px(0.6), "{at} {dots:?} {start:?}");
                        }
                        None => assert_eq!(zoom, 0.4, "{at}"),
                    }
                    let (cards, gaps): (Vec<_>, Vec<_>) = controls
                        .iter()
                        .partition(|(key, _)| key.starts_with("node-"));
                    assert_eq!((cards.len(), gaps.len()), (4, 7), "{at}");
                    for (key, gap) in gaps {
                        let gap = gap.bounds.get();
                        assert!(gap.size.width >= px(22.) && gap.size.height >= px(22.), "{at}");
                        for (_, card) in &cards {
                            let clear = zoom < 0.75 || !gap.intersects(&card.bounds.get());
                            assert!(clear, "{key} over a card at {at}");
                        }
                    }
                });
            }
        }
    }
}
