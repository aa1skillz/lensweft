use super::*;
use gpui::{TestAppContext, px, size};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

#[gpui::test]
fn outline_keyboard_enters_nested_picker_and_preserves_history_on_cancel(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    for (width, view) in [(640., "alt-3"), (1320., "alt-2")] {
        cx.simulate_resize(size(px(width), px(500.)));
        cx.simulate_keystrokes(view);
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.document().clone(),
                d.selected.clone(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
            )
        });
        cx.simulate_keystrokes("alt-o home down down end");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "review");
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(d.selected, before.1);
            assert_eq!(d.document(), &before.0);
            assert_eq!(d.editor().history_state(), before.2);
        });
        cx.simulate_keystrokes("a");
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().unwrap();
            assert_eq!(picker.target.key(), "insert/intake_valid/else/review");
            assert_eq!(s.workbench.drawer, None);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.picker.is_none());
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "review");
            assert_eq!(d.document(), &before.0);
            assert_eq!(d.editor().history_state(), before.2);
            // Alt+2 may have saved an orientation preference to this draft,
            // so assert the actual before/after dirty state, not clean.
            assert_eq!(d.is_dirty(), before.3);
            assert_eq!(d.editor().undo_depth(), before.4);
            assert!(
                s.canvas_controls.borrow()["node-review"]
                    .focus
                    .is_focused(w)
            );
        });
    }
}

#[gpui::test]
fn outline_pages_by_the_visible_list_before_choosing_an_exact_branch_step(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width) in [(Locale::En, 1320.), (Locale::Vi, 352.)] {
        let (studio, test) = cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
        test.simulate_resize(size(px(width), px(440.)));
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            let doc = WorkflowDraft::new(
                "Outline page",
                EditorSession::new(outline_selection_fixture()),
            );
            s.replace_document(
                Document::Editable(Box::new(Draft::new(doc))),
                "fixture",
                w,
                c,
            );
            w.activate_window();
        });
        test.simulate_keystrokes("alt-3 alt-o home");
        outline_frame(test);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().history_state())
        };
        let (before, selected) = studio.read_with(test, |s, _| {
            (snapshot(s), s.document.editable().unwrap().selected.clone())
        });
        test.simulate_keystrokes("pagedown");
        outline_frame(test);
        let reached = test.update(|w, c| {
            let s = studio.read(c);
            let current = s.outline_nav.cursor.clone().unwrap();
            let d = s.document.editable().unwrap();
            let mut rows = vec![];
            collect(d.root(), 0, &s.outline_nav.folded, &mut rows);
            let position = current_row(&rows, Some(&current), None).unwrap();
            assert!(
                position > 3 && position < rows.len() - 1,
                "Outline must page past one row without jumping to End"
            );
            let list = &s.outline_nav.scroll;
            let mut at = list.bounds_for_item(position).unwrap();
            at.origin += list.offset();
            assert!(list.bounds().contains(&at.center()));
            assert!(s.outline_nav.focus.is_focused(w) && d.selected == selected);
            assert_eq!(snapshot(s), before);
            current
        });
        test.simulate_keystrokes("pageup");
        outline_frame(test);
        studio.read_with(test, |s, _| {
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer-if");
            assert_eq!(snapshot(s), before);
        });
        test.simulate_keystrokes("pagedown enter");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(
                s.document.editable().unwrap().selected.as_ref(),
                Some(&reached)
            );
            assert!(
                s.canvas_controls.borrow()[&format!("node-{}", reached.as_str())]
                    .focus
                    .is_focused(w)
            );
            assert!(s.workbench.drawer.is_none());
            assert_eq!(snapshot(s), before);
        });
    }
}

#[gpui::test]
fn outline_selects_and_scrolls_same_id_then_inserts_saves_and_undoes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep.lwflow");
    let copy = dir.path().join("edited.lwflow");
    let node = |id: &str| Node::Action {
        id: Id::new(id).unwrap(),
        action: Action::Log {
            message: "Repeated label".into(),
        },
    };
    let roots = vec![
        node("start"),
        Node::If {
            id: Id::new("guard").unwrap(),
            condition: true,
            then_body: (0..24).map(|i| node(&format!("then-{i}"))).collect(),
            else_body: (0..24).map(|i| node(&format!("else-{i}"))).collect(),
        },
    ];
    let doc = WorkflowDocument::new(Id::new("outline-test").unwrap(), 0, roots).unwrap();
    WorkflowDraft::new("Outline fixture", EditorSession::new(doc.clone()))
        .save_as(&path)
        .unwrap();
    let original = std::fs::read(&path).unwrap();
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(490.)));
    studio.update_in(cx, |s, w, c| s.load_file(path.clone(), w, c));
    cx.simulate_keystrokes("alt-3 alt-o end");
    cx.run_until_parked();
    let list = cx.debug_bounds("outline-scroll").unwrap();
    let active = cx.debug_bounds("outline-else-23").unwrap();
    assert!(list.contains(&active.center()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "else-23");
        assert_eq!(d.document(), &doc);
        let controls = s.canvas_controls.borrow();
        let node = &controls["node-else-23"];
        assert!(node.focus.is_focused(w));
        assert!(
            s.scroll.bounds().contains(&node.bounds.get().center()),
            "selected row {:?}, viewport {:?}, offset {:?}",
            node.bounds.get(),
            s.scroll.bounds(),
            s.scroll.offset()
        );
    });
    cx.simulate_keystrokes("a l o g enter z enter");
    let amended = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.editor().undo_depth(), 1);
        let Node::If { then_body, else_body, .. } = &d.document().body()[1] else { panic!() };
        assert_eq!(then_body.len(), 24);
        assert_eq!(else_body.len(), 25);
        assert_eq!(else_body[23].id().as_str(), "else-23");
        assert!(matches!(&else_body[24], Node::Action { action: Action::Log { message }, .. } if message == "z"));
        d.document().clone()
    });
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    cx.run_until_parked();
    let reopened = Document::open(copy).unwrap();
    assert_eq!(reopened.editable().unwrap().document(), &amended);
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body(), doc.body());
        assert_eq!(d.document().revision(), amended.revision() + 1);
        assert!(!d.editor().can_undo());
    });
    assert_eq!(std::fs::read(path).unwrap(), original);
}

const OUTLINE_SELECTED: &str = "selected-outline-else";
const OUTLINE_REPLACEMENT: &str = "different-outline-else";

fn outline_selection_fixture() -> WorkflowDocument {
    let id = |value: &str| Id::new(value).unwrap();
    let node = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Same label".into(),
        },
    };
    WorkflowDocument::new(
        id("outline-recenter"),
        0,
        vec![Node::If {
            id: id("outer-if"),
            condition: false,
            then_body: (0..32)
                .map(|index| node(&format!("other-{index:02}")))
                .collect(),
            else_body: vec![Node::If {
                id: id("inner-if"),
                condition: false,
                then_body: vec![node("other-nested-arm")],
                else_body: vec![node(OUTLINE_REPLACEMENT), node(OUTLINE_SELECTED)],
            }],
        }],
    )
    .unwrap()
}

fn outline_frame(test: &mut gpui::VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.simulate_next_frame(c);
        w.draw(c).clear(c);
    });
}

fn mount_outline_selection(
    test: &mut TestAppContext,
    locale: Locale,
    width: f32,
    height: f32,
) -> (Entity<Studio>, &mut gpui::VisualTestContext) {
    let (studio, test) = test.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(width), px(height)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        let document = outline_selection_fixture();
        let mut draft = Draft::new(WorkflowDraft::new(
            "Outline existing selection",
            EditorSession::new(document),
        ));
        draft.selected = Some(Id::new(OUTLINE_SELECTED).unwrap());
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        w.activate_window();
    });
    test.simulate_keystrokes("alt-3 alt-o home");
    outline_frame(test);
    (studio, test)
}

#[gpui::test]
fn outline_recenter_finds_the_same_selected_step_and_keeps_explicit_designer_reveal(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 740.)] {
        let (studio, cx) = mount_outline_selection(cx, locale, width, height);
        let id = "outline-selected-outline-else";
        let row = cx
            .debug_bounds(id)
            .expect("mounted exact selected Outline row");
        let viewport = cx.debug_bounds("outline-scroll").unwrap();
        assert!(
            !viewport.contains(&row.center()),
            "SETUP: Home browses away"
        );
        let (wire, history, drawer, scroll) = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer-if");
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                s.workbench.drawer,
                s.scroll.offset(),
            )
        });

        if locale == Locale::Vi {
            let action = cx.debug_bounds("outline-show-selected").unwrap();
            assert!(action.top() >= px(0.) && action.right() <= px(width));
            cx.simulate_click(action.center(), Default::default());
        } else {
            cx.simulate_keystrokes("ctrl-home");
        }
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.workbench.drawer, drawer);
            assert_eq!(s.scroll.offset(), scroll, "do not pan the Designer");
            assert_eq!(s.outline_nav.cursor, d.selected);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            let ax: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = if locale == Locale::Vi {
                "Tìm bước đã chọn trong đề cương"
            } else {
                "Show selected step in Outline"
            };
            assert!(ax["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button" && node["aria"]["label"] == label
            }));
        });
        assert!(
            cx.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&cx.debug_bounds(id).unwrap().center())
        );

        // Enter remains the separately authorized explicit Designer reveal.
        cx.simulate_keystrokes("enter");
        outline_frame(cx);
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let exact = &controls[&format!("node-{OUTLINE_SELECTED}")];
            assert!(exact.focus.is_focused(w));
            assert!(s.scroll.bounds().contains(&exact.bounds.get().center()));
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn outline_recenter_refuses_a_retired_painted_selection_without_retargeting(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = mount_outline_selection(cx, Locale::En, 1320., 740.);
    let old = studio.read_with(cx, |s, _| {
        s.outline_selection_target(s.document.editable().unwrap())
            .unwrap()
    });
    studio.update_in(cx, |s, w, c| {
        // Model a current change after paint, without using a different
        // document name or revision to make stale refusal trivially pass.
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new(OUTLINE_REPLACEMENT).unwrap());
        let new = s
            .outline_selection_target(s.document.editable().unwrap())
            .unwrap();
        assert_ne!(new.painted_selection_id(), old.painted_selection_id());
        assert!(!s.show_outline_selection(&old, w, c));
        assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer-if");
        assert!(s.outline_nav.focus.is_focused(w));
        c.notify();
    });
    outline_frame(cx);
    cx.simulate_keystrokes("ctrl-home");
    outline_frame(cx);
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(s.outline_nav.cursor, d.selected);
        assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_REPLACEMENT);
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn outline_reopen_resumes_the_browsed_row_instead_of_changing_the_designer_selection(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::En, 1320., 740.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = mount_outline_selection(app, locale, width, height);
        cx.simulate_keystrokes("end up");
        outline_frame(cx);
        let (wire, history, dirty, camera, designer_scroll) = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                OUTLINE_REPLACEMENT
            );
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            assert_eq!(
                s.workbench.drawer,
                (locale == Locale::Vi).then_some(Side::Left)
            );
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                d.is_dirty(),
                s.camera,
                s.scroll.offset(),
            )
        });
        // This takes the real keyboard route: a docked Outline goes back
        // to Actions; a compact drawer closes to its rail launcher.
        cx.simulate_keystrokes("escape");
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.workbench.drawer.is_none());
            if locale == Locale::Vi {
                assert!(s.outline && s.library_trigger.is_focused(w));
            } else {
                assert!(!s.outline && s.library_search.focus_handle(c).is_focused(w));
            }
        });

        cx.simulate_keystrokes("alt-o");
        outline_frame(cx);
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.outline && s.outline_nav.focus.is_focused(w));
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                OUTLINE_REPLACEMENT,
                "{locale:?}: reopening Outline must resume the exact browsed row"
            );
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            assert!(s.camera == camera);
            assert_eq!(s.scroll.offset(), designer_scroll);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
        });
        let row = cx.debug_bounds("outline-different-outline-else").unwrap();
        let viewport = cx.debug_bounds("outline-scroll").unwrap();
        assert!(viewport.contains(&row.center()));

        // Request the explicit existing Designer reveal from the restored
        // row; browsing/restoration itself did not select either duplicate.
        cx.simulate_keystrokes("enter");
        outline_frame(cx);
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_REPLACEMENT);
            assert!(
                s.canvas_controls.borrow()["node-different-outline-else"]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
            assert_eq!(d.is_dirty(), dirty);
        });
    }
}

#[gpui::test]
fn outline_reopen_refuses_the_browse_cursor_of_a_same_wire_different_instance(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = mount_outline_selection(app, Locale::En, 1320., 740.);
    cx.simulate_keystrokes("end up");
    outline_frame(cx);
    let (wire, revision) = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(
            s.outline_nav.cursor.as_ref().unwrap().as_str(),
            OUTLINE_REPLACEMENT
        );
        (d.portable_test_wire().unwrap(), d.document().revision())
    });
    cx.simulate_keystrokes("escape");
    outline_frame(cx);
    studio.update_in(cx, |s, w, c| {
        // Isolate session identity: everything persisted and selected is
        // identical, but the authored document instance itself is new.
        let mut draft = Draft::new(WorkflowDraft::new(
            "Outline existing selection",
            EditorSession::new(outline_selection_fixture()),
        ));
        draft.selected = Some(Id::new(OUTLINE_SELECTED).unwrap());
        assert_eq!(draft.document().revision(), revision);
        assert_eq!(draft.portable_test_wire().unwrap(), wire);
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
    });
    cx.simulate_keystrokes("alt-o");
    outline_frame(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.outline_nav.focus.is_focused(w));
        assert_eq!(
            s.outline_nav.cursor.as_ref().unwrap().as_str(),
            OUTLINE_SELECTED
        );
        assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
        assert_eq!(d.portable_test_wire().unwrap(), wire);
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn mounted_docked_outline_escape_distinguishes_bound_dismiss_from_raw_outline_route(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = mount_outline_selection(app, Locale::En, 1320., 740.);
    cx.simulate_keystrokes("end up");
    outline_frame(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.outline && s.outline_nav.focus.is_focused(w));
        assert!(s.show_panel(Panel::Actions, w));
        assert!(s.workbench.drawer.is_none() && s.workbench.drag.is_none());
        assert!(!s.workbench.focus);
    });
    let did_dispatch_dismiss = Rc::new(Cell::new(None));
    let observed = did_dispatch_dismiss.clone();
    let _observer = cx.update(|_, c| {
        c.observe_keystrokes(move |event, _, _| {
            if event.keystroke.key == "escape" {
                observed.set(Some(event.action.as_deref().is_some_and(|action| {
                    action.as_any().is::<crate::studio::Dismiss>()
                })));
            }
        })
    });

    cx.simulate_keystrokes("escape");
    outline_frame(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let dismiss = did_dispatch_dismiss.get();
        let outline_focus = s.outline_nav.focus.is_focused(w);
        let search_focus = s.library_search.focus_handle(c).is_focused(w);
        eprintln!(
            "A83_DOCKED_ESCAPE: Dismiss={dismiss:?} outline={} outline_focus={outline_focus} search_focus={search_focus} drawer={:?}",
            s.outline, s.workbench.drawer
        );
        assert!(s.workbench.drawer.is_none());
        assert!(
            !s.outline,
            "docked Escape must leave Outline for Actions: Dismiss={dismiss:?}, Outline focused={outline_focus}",
        );
        assert!(search_focus, "docked Escape must restore Actions Search focus");
    });
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn distinguish_reopen_after_actual_outline_exit(
    app: &mut TestAppContext,
    locale: Locale,
    w: f32,
    h: f32,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = mount_outline_selection(app, locale, w, h);
    cx.simulate_keystrokes("end up");
    outline_frame(cx);
    let (wire, history) = cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.outline && s.outline_nav.focus.is_focused(w));
        assert_eq!(
            s.outline_nav.cursor.as_ref().unwrap().as_str(),
            OUTLINE_REPLACEMENT
        );
        assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
        (d.portable_test_wire().unwrap(), d.editor().history_state())
    });
    if locale == Locale::En {
        let action = cx
            .debug_bounds("a83-test-actions-tab")
            .expect("real docked Actions button");
        cx.simulate_click(action.center(), Default::default());
    } else {
        cx.simulate_keystrokes("escape");
    }
    outline_frame(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.workbench.drawer.is_none());
        if locale == Locale::En {
            assert!(
                !s.outline,
                "physical Actions-tab activation must leave Outline"
            );
            assert!(
                s.library_search.focus_handle(c).is_focused(w),
                "Actions Search must own focus"
            );
        } else {
            assert!(s.outline, "compact Escape must only dismiss the drawer");
            assert!(
                s.library_trigger.is_focused(w),
                "compact Escape must restore its launcher"
            );
        }
        assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
        assert_eq!(d.portable_test_wire().unwrap(), wire);
    });
    cx.simulate_keystrokes("alt-o");
    outline_frame(cx);
    outline_frame(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        let actual = s.outline_nav.cursor.as_ref().unwrap().as_str();
        assert!(s.outline && s.outline_nav.focus.is_focused(w));
        assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
        assert_eq!(d.portable_test_wire().unwrap(), wire);
        assert_eq!(d.editor().history_state(), history);
        assert_eq!(
            actual, OUTLINE_REPLACEMENT,
            "A83_INTENDED_RESUME_RED after successful physical exit/reopen: {locale:?}"
        );
    });
    let row = cx.debug_bounds("outline-different-outline-else").unwrap();
    assert!(
        cx.debug_bounds("outline-scroll")
            .unwrap()
            .contains(&row.center())
    );
    cx.simulate_keystrokes("enter");
    outline_frame(cx);
    outline_frame(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_REPLACEMENT);
        assert!(
            s.canvas_controls.borrow()["node-different-outline-else"]
                .focus
                .is_focused(w)
        );
        assert_eq!(d.portable_test_wire().unwrap(), wire);
        assert_eq!(d.editor().history_state(), history);
        assert_eq!(d.editor().undo_depth(), 0);
    });
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn docked_outline_browse_discriminator_uses_the_actual_actions_tab(app: &mut TestAppContext) {
    distinguish_reopen_after_actual_outline_exit(app, Locale::En, 1320., 740.);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn compact_outline_browse_discriminator_retains_actual_drawer_dismissal(app: &mut TestAppContext) {
    distinguish_reopen_after_actual_outline_exit(app, Locale::Vi, 352., 320.);
}

#[gpui::test]
fn outline_browses_only_same_sequence_peers_before_explicit_reveal(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 740.)] {
        let (studio, cx) = mount_outline_selection(cx, locale, width, height);
        cx.simulate_keystrokes("ctrl-home");
        outline_frame(cx);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
            )
        };
        let before = studio.read_with(cx, |s, _| {
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                OUTLINE_SELECTED
            );
            snapshot(s)
        });
        for (key, id) in [
            ("ctrl-up", OUTLINE_REPLACEMENT),
            ("ctrl-up", OUTLINE_REPLACEMENT),
            ("ctrl-down", OUTLINE_SELECTED),
            ("ctrl-down", OUTLINE_SELECTED),
            ("up", OUTLINE_REPLACEMENT),
            ("ctrl-up", OUTLINE_REPLACEMENT),
        ] {
            cx.simulate_keystrokes(key);
            outline_frame(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert_eq!(
                    s.outline_nav.cursor.as_ref().unwrap().as_str(),
                    id,
                    "OUTLINE_SAME_SEQUENCE_BROWSE_MISSING"
                );
                assert!(s.outline_nav.focus.is_focused(w));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    OUTLINE_SELECTED
                );
                assert_eq!(snapshot(s), before);
            });
        }
        cx.simulate_keystrokes("enter");
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                OUTLINE_REPLACEMENT
            );
            assert!(
                s.canvas_controls.borrow()[&format!("node-{OUTLINE_REPLACEMENT}")]
                    .focus
                    .is_focused(w)
            );
            assert!(s.workbench.drawer.is_none());
            assert_eq!(snapshot(s), before);
        });
    }
}

#[gpui::test]
fn outline_toolbar_inserts_after_browsed_nested_step_and_cancel_keeps_draft(
    test: &mut TestAppContext,
) {
    test.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 740.)] {
        let (studio, cx) = mount_outline_selection(test, locale, width, height);
        cx.simulate_keystrokes("ctrl-home ctrl-up");
        outline_frame(cx);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
            )
        };
        let before = studio.read_with(cx, |s, _| {
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                OUTLINE_REPLACEMENT
            );
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                OUTLINE_SELECTED
            );
            snapshot(s)
        });
        let action = cx
            .debug_bounds("outline-insert-after-cursor")
            .expect("OUTLINE_INSERT_AFTER_CURSOR_CONTROL_MISSING");
        assert!(action.left() >= px(0.) && action.right() <= px(width));
        cx.simulate_click(action.center(), Default::default());
        outline_frame(cx);
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().expect("mounted exact Picker");
            assert_eq!(
                picker.target.key(),
                format!("insert/outer-if/else/inner-if/else/{OUTLINE_REPLACEMENT}")
            );
            assert_eq!(snapshot(s), before);
        });
        cx.simulate_keystrokes("escape");
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.picker.is_none());
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                OUTLINE_REPLACEMENT
            );
            assert!(
                s.canvas_controls.borrow()[&format!("node-{OUTLINE_REPLACEMENT}")]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(snapshot(s), before);
        });
    }
}

#[gpui::test]
fn compact_outline_shows_scope_on_browsed_nested_step_without_selecting(test: &mut TestAppContext) {
    test.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = mount_outline_selection(test, Locale::Vi, 352., 320.);
    cx.simulate_keystrokes("ctrl-home ctrl-up");
    outline_frame(cx);
    let scope = cx
        .debug_bounds("outline-cursor-scope-different-outline-else")
        .expect("COMPACT_OUTLINE_CURSOR_SCOPE_MISSING");
    let row = cx.debug_bounds("outline-different-outline-else").unwrap();
    let viewport = cx.debug_bounds("outline-scroll").unwrap();
    assert!(row.contains(&scope.center()) && viewport.contains(&scope.center()));
    assert!(
        cx.debug_bounds("outline-cursor-scope-selected-outline-else")
            .is_none()
    );
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
        assert!(!draft.editor().can_undo());
    });
}

#[gpui::test]
fn outline_delayed_reveal_does_not_override_a_newer_canvas_pan(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount_outline_selection(app, Locale::Vi, 352., 440.);
    let id = Id::new(OUTLINE_SELECTED).unwrap();
    let (pose, bytes) = studio.update_in(test, |s, w, c| {
        let target = s
            .outline_selection_target(s.document.editable().unwrap())
            .unwrap();
        s.visit_outline(&target, false, w, c);
        let key = format!("node-{}", id.as_str());
        assert!(s.canvas_controls.borrow()[&key].focus.is_focused(w));
        // Isolate camera ownership between the actual Outline route and
        // its scheduled frame, not the operating system's wheel timing.
        let new_offset = gpui::point(px(0.), px(0.));
        assert_ne!(
            s.scroll.offset(),
            new_offset,
            "fixture initially revealed a distant step"
        );
        s.scroll.set_offset(new_offset);
        (new_offset, s.document.editable().unwrap().workflow_bytes())
    });
    for _ in 0..3 {
        outline_frame(test);
    }
    test.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(
            s.scroll.offset(),
            pose,
            "OUTLINE_DELAYED_REVEAL_OVERRIDES_CAMERA"
        );
        assert_eq!(draft.selected.as_ref(), Some(&id));
        assert_eq!(draft.workflow_bytes(), bytes);
        assert!(!draft.editor().can_undo());
        assert!(
            s.canvas_controls.borrow()[&format!("node-{}", id.as_str())]
                .focus
                .is_focused(w)
        );
    });
}

#[gpui::test]
fn outline_browses_exact_controlling_if_without_changing_designer_selection(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 740.)] {
        let (studio, test) = mount_outline_selection(app, locale, width, height);
        test.simulate_keystrokes("ctrl-home");
        outline_frame(test);
        let before = studio.read_with(test, |s, _| s.scroll.offset());
        let button = test
            .debug_bounds("outline-browse-parent")
            .expect("OUTLINE_CONTROLLING_IF_BROWSE_MISSING");
        if locale == Locale::Vi {
            test.simulate_click(button.center(), Default::default());
        } else {
            test.simulate_keystrokes("alt-up");
        }
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "inner-if");
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.scroll.offset(), before);
            assert!(!draft.editor().can_undo());
        });
        test.simulate_keystrokes("alt-up");
        outline_frame(test);
        studio.read_with(test, |s, _| {
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer-if");
        });
        assert!(test.debug_bounds("outline-browse-parent").is_none());
    }
}

#[gpui::test]
fn outline_toolbar_reveals_exact_browsed_condition_in_designer(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 740.)] {
        let (studio, test) = mount_outline_selection(app, locale, width, height);
        test.simulate_keystrokes("ctrl-home");
        outline_frame(test);
        assert!(
            test.debug_bounds("outline-reveal-browsed-condition")
                .is_none()
        );
        test.simulate_keystrokes("alt-up");
        outline_frame(test);
        let before = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "inner-if");
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            draft.workflow_bytes()
        });
        let button = test
            .debug_bounds("outline-reveal-browsed-condition")
            .expect("OUTLINE_REVEAL_BROWSED_CONDITION_MISSING");
        assert!(button.left() >= px(0.) && button.right() <= px(width));
        test.simulate_click(button.center(), Default::default());
        for _ in 0..3 {
            outline_frame(test);
        }
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let card = &controls["node-inner-if"];
            assert!(card.focus.is_focused(w));
            assert!(s.scroll.bounds().contains(&card.bounds.get().center()));
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "inner-if");
            assert_eq!(d.workflow_bytes(), before);
            assert!(!d.editor().can_undo());
        });
    }
}

#[gpui::test]
fn outline_browses_exact_branch_headings_then_reveals_designer_choice(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 740.)] {
        let (studio, cx) = mount_outline_selection(cx, locale, width, height);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
            )
        };
        let (before, scroll, drawer) = cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer-if");
            (snapshot(s), s.scroll.offset(), s.workbench.drawer)
        });

        // GPUI keyboard action: skip every same-label Then sibling to the
        // exact nested If beginning Else, without changing Designer selection.
        cx.simulate_keystrokes("ctrl-shift-right");
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                "inner-if",
                "R3_OUTLINE_ELSE_BRANCH_BROWSE_MISSING"
            );
            assert!(s.outline_nav.focus.is_focused(w));
        });
        cx.simulate_keystrokes("home");
        outline_frame(cx);
        let heading = cx.debug_bounds("outline-branch-outer-if-then").unwrap();
        assert!(
            cx.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&heading.center())
        );
        cx.simulate_click(heading.center(), Default::default());
        outline_frame(cx);

        for (keys, expected, selector) in [
            ("", "other-00", "outline-other-00"),
            ("ctrl-shift-right", "other-00", "outline-other-00"),
            ("alt-up", "outer-if", "outline-outer-if"),
            ("ctrl-shift-right", "inner-if", "outline-inner-if"),
            ("ctrl-right", "other-nested-arm", "outline-other-nested-arm"),
            (
                "alt-up ctrl-shift-right",
                OUTLINE_REPLACEMENT,
                "outline-different-outline-else",
            ),
        ] {
            if !keys.is_empty() {
                cx.simulate_keystrokes(keys);
                outline_frame(cx);
            }
            cx.update(|w, c| {
                let s = studio.read(c);
                assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), expected);
                assert!(s.outline_nav.focus.is_focused(w));
                assert_eq!(s.workbench.drawer, drawer);
                assert_eq!(s.scroll.offset(), scroll);
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
                assert_eq!(snapshot(s), before);
            });
            assert!(
                cx.debug_bounds("outline-scroll")
                    .unwrap()
                    .contains(&cx.debug_bounds(selector).unwrap().center())
            );
        }

        cx.simulate_keystrokes("enter");
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_REPLACEMENT);
            assert!(
                s.canvas_controls.borrow()[&format!("node-{OUTLINE_REPLACEMENT}")]
                    .focus
                    .is_focused(w)
            );
            assert!(s.workbench.drawer.is_none());
            assert_eq!(snapshot(s), before);
        });
    }
}

#[gpui::test]
fn outline_empty_nested_arm_adds_first_action_through_exact_picker(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s| Id::new(s).unwrap();
    let log = |name| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "same label".into(),
        },
    };
    for (locale, width, height) in [(Locale::Vi, 352., 430.), (Locale::En, 1320., 740.)] {
        let document = WorkflowDocument::new(
            id("outline-first-empty-arm"),
            0,
            vec![Node::If {
                id: id("outer"),
                condition: false,
                then_body: vec![Node::If {
                    id: id("inner"),
                    condition: false,
                    then_body: vec![log("then-peer")],
                    else_body: vec![],
                }],
                else_body: vec![log("else-peer")],
            }],
        )
        .unwrap();
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Outline empty branch",
                EditorSession::new(document.clone()),
            ));
            draft.select_view(View::Steps);
            draft.selected = Some(id("else-peer"));
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
        });
        test.simulate_keystrokes("alt-o");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.outline && s.show_panel(Panel::Actions, w));
            assert!(s.outline_nav.focus.is_rendered(w));
            assert!(s.outline_nav.focus.is_focused(w));
        });
        test.simulate_keystrokes("home");
        outline_frame(test);
        studio.read_with(test, |s, _| {
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer");
        });
        test.simulate_keystrokes("ctrl-right");
        outline_frame(test);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
                d.selected.clone(),
            )
        };
        let before = studio.read_with(test, |s, _| {
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "inner");
            (snapshot(s), s.workbench.drawer, s.scroll.offset())
        });
        let exact = |s: &Studio| {
            let p = s.picker.as_ref().expect("R3_OUTLINE_EMPTY_ARM_NO_PICKER");
            assert_eq!(p.target.key(), "insert/outer/then/inner/else/~");
            assert!(p.target.slot.left.is_none() && p.target.slot.right.is_none());
            assert!(p.searching());
            assert_eq!(p.restore_focus.as_ref(), Some(&s.outline_nav.focus));
            assert_eq!(snapshot(s), before.0);
        };
        // Exact empty Else selected by keyboard still requires explicit
        // Picker submission before the Editor may mutate.
        test.simulate_keystrokes("ctrl-shift-right");
        outline_frame(test);
        studio.read_with(test, |s, _| exact(s));
        test.simulate_keystrokes("escape");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "inner");
            assert!(s.picker.is_none());
            assert_eq!((snapshot(s), s.workbench.drawer, s.scroll.offset()), before);
        });

        // Verify the rendered control on both layout bands.
        let control = test.debug_bounds("outline-add-first-inner-else").unwrap();
        assert!(
            test.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&control.center())
        );
        test.simulate_click(control.center(), Default::default());
        outline_frame(test);
        studio.read_with(test, |s, _| exact(s));
        if locale == Locale::En {
            test.simulate_keystrokes("l o g enter x enter");
            outline_frame(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                let [
                    Node::If {
                        then_body,
                        else_body,
                        ..
                    },
                ] = d.document().body()
                else {
                    panic!("outer branch structure changed");
                };
                let [
                    Node::If {
                        then_body,
                        else_body: inner_else,
                        ..
                    },
                ] = then_body.as_slice()
                else {
                    panic!("inner branch structure changed");
                };
                assert_eq!(else_body.as_slice(), &[log("else-peer")]);
                assert_eq!(then_body.as_slice(), &[log("then-peer")]);
                let [
                    Node::Action {
                        action: Action::Log { message },
                        ..
                    },
                ] = inner_else.as_slice()
                else {
                    panic!("exact nested empty arm must contain only the new action");
                };
                assert_eq!(message, "x");
                assert!(s.picker.is_none());
                assert_eq!(d.editor().undo_depth(), 1);
            });
            test.simulate_keystrokes("ctrl-z");
            outline_frame(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.document().body(), document.body());
                assert_eq!(d.editor().undo_depth(), 0);
                assert!(!d.is_dirty());
            });
        } else {
            test.simulate_keystrokes("escape");
            outline_frame(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.picker.is_none() && s.outline_nav.focus.is_focused(w));
                assert_eq!(snapshot(s), before.0);
            });
        }
    }
}

#[gpui::test]
fn outline_folds_nested_branches_and_reveals_exact_selection_without_editing(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s| Id::new(s).unwrap();
    let mut body = outline_selection_fixture().body().to_vec();
    body.push(Node::If {
        id: id("other-root-if"),
        condition: false,
        then_body: vec![Node::Action {
            id: id("other-root-child"),
            action: Action::Log {
                message: "Same label".into(),
            },
        }],
        else_body: vec![],
    });
    let document = WorkflowDocument::new(id("outline-fold"), 0, body).unwrap();
    for (locale, width, height) in [(Locale::Vi, 352., 430.), (Locale::En, 1320., 740.)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Outline folds",
                EditorSession::new(document.clone()),
            ));
            draft.select_view(View::Steps);
            draft.selected = Some(id(OUTLINE_SELECTED));
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
        });
        test.simulate_keystrokes("alt-o");
        outline_frame(test);
        test.simulate_keystrokes("home");
        outline_frame(test);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
                d.selected.clone(),
                s.camera,
                s.scroll.offset(),
                s.workbench.drawer,
            )
        };
        let before = test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor.as_ref(), Some(&id("outer-if")));
            snapshot(s)
        });
        assert!(test.debug_bounds("outline-selected-outline-else").is_some());
        test.simulate_keystrokes("left");
        outline_frame(test);
        assert!(
            test.debug_bounds("outline-selected-outline-else").is_none(),
            "R3_OUTLINE_FOLDED_DESCENDANT_STILL_MOUNTED"
        );
        test.simulate_keystrokes("down");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.outline_nav.cursor.as_ref(), Some(&id("other-root-if")));
            assert!(s.outline_nav.focus.is_focused(w));
            assert!(
                snapshot(s) == before,
                "browsing folds must not change Designer or Editor state"
            );
        });
        let disclosure = test.debug_bounds("outline-fold-other-root-if").unwrap();
        assert!(
            test.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&disclosure.center())
        );
        test.simulate_click(disclosure.center(), Default::default());
        outline_frame(test);
        assert!(test.debug_bounds("outline-other-root-child").is_none());

        // Recenter the selected, previously hidden leaf. Only its controlling
        // scopes should reopen; the unrelated fold stays in effect.
        test.simulate_keystrokes("ctrl-home");
        outline_frame(test);
        let selected = test.debug_bounds("outline-selected-outline-else").unwrap();
        assert!(
            test.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&selected.center())
        );
        assert!(test.debug_bounds("outline-other-root-child").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.outline_nav.cursor.as_ref(), Some(&id(OUTLINE_SELECTED)));
            assert!(s.outline_nav.focus.is_focused(w));
            assert!(s.picker.is_none());
            assert!(
                snapshot(s) == before,
                "browsing folds must not change Designer or Editor state"
            );
        });

        // The non-conditional Right key does not change the projection;
        // expanding a focused condition remains a pure browser action.
        test.simulate_keystrokes("right end right");
        outline_frame(test);
        assert!(test.debug_bounds("outline-other-root-child").is_some());
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.outline_nav.cursor.as_ref(), Some(&id("other-root-if")));
            assert!(s.outline_nav.focus.is_focused(w));
            assert!(
                snapshot(s) == before,
                "browsing folds must not change Designer or Editor state"
            );
        });
    }
}

#[gpui::test]
fn outline_compares_the_other_arm_and_returns_to_the_exact_browsed_step(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 430.), (Locale::En, 1320., 740.)] {
        let (studio, test) = mount_outline_selection(cx, locale, width, height);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
                d.selected.clone(),
                s.camera,
                s.scroll.offset(),
                s.workbench.drawer,
            )
        };
        test.simulate_keystrokes("ctrl-home");
        outline_frame(test);
        let before = test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                OUTLINE_SELECTED
            );
            snapshot(s)
        });

        // The two labels are identical, and the outer arm is long. Do not
        // jump by title, go to the outer If, or select the Designer card.
        test.simulate_keystrokes("alt-down");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                "other-nested-arm",
                "R3_OUTLINE_OTHER_ARM_BROWSE_MISSING"
            );
            assert!(s.picker.is_none() && s.outline_nav.focus.is_focused(w));
            assert!(snapshot(s) == before);
        });
        assert!(
            test.debug_bounds("outline-scroll").unwrap().contains(
                &test
                    .debug_bounds("outline-other-nested-arm")
                    .unwrap()
                    .center()
            )
        );

        // Use the actual painted control to return. A naive jump to the
        // first Else action would incorrectly land on OUTLINE_REPLACEMENT.
        let control = test.debug_bounds("outline-browse-other-branch").unwrap();
        assert!(control.left() >= px(0.) && control.right() <= px(width));
        test.simulate_click(control.center(), Default::default());
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                OUTLINE_SELECTED
            );
            assert!(s.picker.is_none() && s.outline_nav.focus.is_focused(w));
            assert!(snapshot(s) == before);
        });

        // An ordinary intervening browse retires the comparison, even
        // if it later revisits the same Then step without editing the draft.
        for key in ["alt-down", "alt-up", "ctrl-right", "alt-down"] {
            test.simulate_keystrokes(key);
            outline_frame(test);
        }
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(
                s.outline_nav.cursor.as_ref().unwrap().as_str(),
                OUTLINE_REPLACEMENT
            );
            assert!(s.picker.is_none() && s.outline_nav.focus.is_focused(w));
            assert!(snapshot(s) == before);
        });
    }
}

#[gpui::test]
fn outline_other_empty_arm_opens_exact_picker_and_cancel_returns_to_browsed_step(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |name| Id::new(name).unwrap();
    let log = |name| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Same label".into(),
        },
    };
    let document = WorkflowDocument::new(
        id("outline-empty-sibling"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: false,
            then_body: vec![Node::If {
                id: id("inner"),
                condition: false,
                then_body: vec![log("first-then"), log("last-then")],
                else_body: vec![],
            }],
            else_body: vec![log("designer-selection")],
        }],
    )
    .unwrap();

    for (locale, width, height) in [(Locale::Vi, 352., 430.), (Locale::En, 1320., 740.)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Outline empty sibling",
                EditorSession::new(document.clone()),
            ));
            draft.select_view(View::Steps);
            draft.selected = Some(id("designer-selection"));
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
        });
        for key in ["alt-o", "home", "ctrl-right", "ctrl-right", "ctrl-down"] {
            test.simulate_keystrokes(key);
            outline_frame(test);
        }
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
                d.selected.clone(),
                s.scroll.offset(),
                s.workbench.drawer,
            )
        };
        let before = test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor, Some(id("last-then")));
            assert_eq!(
                s.document.editable().unwrap().selected,
                Some(id("designer-selection"))
            );
            snapshot(s)
        });

        if locale == Locale::Vi {
            test.simulate_keystrokes("alt-down");
        } else {
            let control = test
                .debug_bounds("outline-add-first-other-branch")
                .expect("OUTLINE_EMPTY_SIBLING_PICKER_NOT_OFFERED");
            assert!(control.left() >= px(0.) && control.right() <= px(width));
            test.simulate_click(control.center(), Default::default());
        }
        outline_frame(test);
        studio.read_with(test, |s, _| {
            let picker = s
                .picker
                .as_ref()
                .expect("OUTLINE_EMPTY_SIBLING_PICKER_NOT_OFFERED");
            assert_eq!(picker.target.key(), "insert/outer/then/inner/else/~");
            assert!(picker.searching());
            assert_eq!(picker.restore_focus.as_ref(), Some(&s.outline_nav.focus));
            assert!(snapshot(s) == before);
        });

        test.simulate_keystrokes("escape");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.picker.is_none() && s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor, Some(id("last-then")));
            assert!(snapshot(s) == before);
        });

        if locale == Locale::En {
            test.simulate_keystrokes("alt-down");
            outline_frame(test);
            test.simulate_keystrokes("l o g enter x enter");
            outline_frame(test);
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                let [
                    Node::If {
                        then_body,
                        else_body,
                        ..
                    },
                ] = draft.document().body()
                else {
                    panic!("exact outer If");
                };
                assert_eq!(else_body.as_slice(), &[log("designer-selection")]);
                let [
                    Node::If {
                        then_body,
                        else_body,
                        ..
                    },
                ] = then_body.as_slice()
                else {
                    panic!("exact inner If");
                };
                assert_eq!(then_body.as_slice(), &[log("first-then"), log("last-then")]);
                let [
                    Node::Action {
                        action: Action::Log { message },
                        ..
                    },
                ] = else_body.as_slice()
                else {
                    panic!("the new action belongs only to the formerly empty sibling");
                };
                assert_eq!(message, "x");
                assert!(s.picker.is_none());
                assert_eq!(draft.editor().undo_depth(), before.3 + 1);
            });
            test.simulate_keystrokes("ctrl-z");
            outline_frame(test);
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.document().body(), document.body());
                assert_eq!(draft.editor().undo_depth(), before.3);
                assert_eq!(draft.is_dirty(), before.2);
            });
        }
    }
}

#[gpui::test]
fn outline_empty_arm_apply_reveals_and_continues_on_the_exact_new_row(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |name: &str| Id::new(name).unwrap();
    let existing = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "x".into(),
        },
    };
    let then_rows: Vec<_> = (0..28)
        .map(|index| existing(&format!("then-neighbour-{index:02}")))
        .collect();
    let document = WorkflowDocument::new(
        id("outline-return-after-apply"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: false,
            then_body: vec![Node::If {
                id: id("inner"),
                condition: false,
                then_body: then_rows.clone(),
                else_body: vec![],
            }],
            else_body: vec![existing("canvas-selection")],
        }],
    )
    .unwrap();

    for (locale, width, height) in [(Locale::Vi, 352., 430.), (Locale::En, 1320., 740.)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Outline Apply return",
                EditorSession::new(document.clone()),
            ));
            draft.select_view(View::Steps);
            draft.selected = Some(id("canvas-selection"));
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
        });
        for key in ["alt-o", "home", "ctrl-right", "ctrl-right"] {
            test.simulate_keystrokes(key);
            outline_frame(test);
        }
        let (undo, dirty, drawer) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor, Some(id("then-neighbour-00")));
            assert_eq!(draft.selected, Some(id("canvas-selection")));
            (
                draft.editor().undo_depth(),
                draft.is_dirty(),
                s.workbench.drawer,
            )
        });
        test.simulate_keystrokes("alt-down");
        outline_frame(test);
        studio.read_with(test, |s, _| {
            let picker = s.picker.as_ref().expect("SETUP: V43 sibling Picker");
            assert!(picker.searching());
            assert_eq!(picker.target.key(), "insert/outer/then/inner/else/~");
        });
        test.simulate_keystrokes("l o g enter x enter");
        outline_frame(test);
        outline_frame(test);
        let new = test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.picker.is_none(), "SETUP: native Apply closed");
            assert_eq!(d.editor().undo_depth(), undo + 1);
            let [
                Node::If {
                    then_body,
                    else_body,
                    ..
                },
            ] = d.document().body()
            else {
                panic!("outer If");
            };
            assert_eq!(else_body.as_slice(), &[existing("canvas-selection")]);
            let [
                Node::If {
                    then_body,
                    else_body,
                    ..
                },
            ] = then_body.as_slice()
            else {
                panic!("inner If");
            };
            assert_eq!(then_body, &then_rows);
            let [
                Node::Action {
                    id: new,
                    action: Action::Log { message },
                },
            ] = else_body.as_slice()
            else {
                panic!("exact formerly empty Else has exactly one real action");
            };
            assert_eq!(message, "x");
            assert_eq!(d.selected.as_ref(), Some(new));
            assert_eq!(
                s.outline_nav.cursor.as_ref(),
                Some(new),
                "OUTLINE_APPLY_RETURNED_TO_RETIRED_SOURCE_ROW"
            );
            assert!(s.outline_browse_still_owned() && s.outline_nav.focus.is_focused(w));
            assert_eq!(s.workbench.drawer, drawer);
            new.clone()
        });
        studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            let mut rows = vec![];
            collect(draft.root(), 0, &s.outline_nav.folded, &mut rows);
            let position = rows
                .iter()
                .position(|row| row.node().map(Node::id) == Some(&new))
                .expect("exact newly authored ID must occur in the mounted Outline rows");
            let list = &s.outline_nav.scroll;
            let mut at = list
                .bounds_for_item(position)
                .expect("exact authored row must have native bounds");
            assert!(
                !at.is_empty(),
                "exact authored row must have nonempty geometry"
            );
            at.origin += list.offset();
            assert!(
                list.bounds().contains(&at.center()),
                "exact newly authored Outline row must be physically visible"
            );
        });

        // Ctrl+Up in the new one-action arm is an inert same-sequence
        // boundary. In the previous arm it would act on another authored row.
        test.simulate_keystrokes("ctrl-up");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.outline_nav.cursor.as_ref(), Some(&new));
            assert!(s.outline_nav.focus.is_focused(w));
        });
        test.simulate_keystrokes("ctrl-z");
        outline_frame(test);
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().body(), document.body());
            assert_eq!(d.editor().undo_depth(), undo);
            assert_eq!(d.is_dirty(), dirty);
        });
    }
}

#[gpui::test]
fn docked_outline_tab_return_retires_the_old_browse_before_inserting(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |name: &str| Id::new(name).unwrap();
    let action = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Duplicate authored caption".into(),
        },
    };
    let workflow = WorkflowDocument::new(
        id("outline-retired-browse"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: false,
            then_body: vec![action("selected-originally"), action("browsed-originally")],
            else_body: vec![action("new-canvas-selection"), action("else-tail")],
        }],
    )
    .unwrap();
    for (locale, width) in [(Locale::En, 1320.), (Locale::Vi, 1080.)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(740.)));
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Outline exact Tab re-entry",
                EditorSession::new(workflow.clone()),
            ));
            draft.select_view(View::Steps);
            draft.selected = Some(id("selected-originally"));
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        for event in ["alt-o", "home", "ctrl-right", "ctrl-down"] {
            test.simulate_keystrokes(event);
            outline_frame(test);
        }
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.show_panel(Panel::Actions, w) && s.workbench.drawer.is_none());
            assert!(s.outline_nav.focus.is_focused(w) && s.outline_browse_still_owned());
            assert_eq!(s.outline_nav.cursor, Some(id("browsed-originally")));
            assert_eq!(
                s.document.editable().unwrap().selected,
                Some(id("selected-originally"))
            );
        });

        // An unchanged visit must not be reset merely because actual
        // focus leaves and comes back.
        test.simulate_keystrokes("tab");
        outline_frame(test);
        test.update(|w, c| assert!(!studio.read(c).outline_nav.focus.is_focused(w)));
        test.simulate_keystrokes("shift-tab");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.outline_nav.focus.is_focused(w) && s.outline_browse_still_owned());
            assert_eq!(s.outline_nav.cursor, Some(id("browsed-originally")));
        });

        // Real pointer selection in the other arm leaves Outline docked.
        let card = test.update(|w, c| {
            let s = studio.read(c);
            let controls = s.canvas_controls.borrow();
            let card = &controls["node-new-canvas-selection"];
            let bounds = card.bounds.get();
            assert!(card.drawn && card.focus.is_rendered(w));
            assert!(s.scroll.bounds().contains(&bounds.center()));
            bounds
        });
        test.simulate_click(card.center(), Default::default());
        outline_frame(test);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
            )
        };
        let baseline = test.update(|w, c| {
            let s = studio.read(c);
            assert!(!s.outline_nav.focus.is_focused(w));
            assert!(s.outline && s.workbench.drawer.is_none());
            assert_eq!(
                s.document.editable().unwrap().selected,
                Some(id("new-canvas-selection"))
            );
            snapshot(s)
        });
        for _ in 0..64 {
            if test.update(|w, c| studio.read(c).outline_nav.focus.is_focused(w)) {
                break;
            }
            test.simulate_keystrokes("shift-tab");
            outline_frame(test);
        }
        outline_frame(test);
        let fresh_browse = test.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.outline_nav.focus.is_focused(w),
                "SETUP: native Tab reached the docked Outline"
            );
            s.outline_browse_still_owned()
                && s.outline_nav.cursor.as_ref().map(Id::as_str) == Some("new-canvas-selection")
        });

        test.simulate_keystrokes("a");
        outline_frame(test);
        studio.read_with(test, |s, _| {
            let picker = s
                .picker
                .as_ref()
                .expect("SETUP: native Outline Insert After");
            assert_eq!(
                picker.target.key(),
                "insert/outer/else/new-canvas-selection",
                "OUTLINE_TAB_RETURN_INSERT_USED_RETIRED_ROW"
            );
            assert_eq!(
                picker.target.slot.right.as_ref().map(Id::as_str),
                Some("else-tail")
            );
            assert!(
                fresh_browse,
                "Tab renewed the exact browse before the command"
            );
            assert_eq!(snapshot(s), baseline);
        });
        test.simulate_keystrokes("escape");
        outline_frame(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.picker.is_none()
                    && s.canvas_controls.borrow()["node-new-canvas-selection"]
                        .focus
                        .is_focused(w)
            );
            assert_eq!(
                s.document.editable().unwrap().selected,
                Some(id("new-canvas-selection"))
            );
            assert_eq!(snapshot(s), baseline);
        });
    }
}

#[gpui::test]
fn r4_outline_focus_selected_path_hides_unrelated_nested_conditions_and_restores(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s| Id::new(s).unwrap();
    let mut body = outline_selection_fixture().body().to_vec();
    body.push(Node::If {
        id: id("r4-unrelated-root"),
        condition: false,
        then_body: vec![Node::If {
            id: id("r4-unrelated-inner"),
            condition: true,
            then_body: vec![Node::Action {
                id: id("r4-hidden-leaf"),
                action: Action::Log {
                    message: "Other branch".into(),
                },
            }],
            else_body: vec![],
        }],
        else_body: vec![],
    });
    let document = WorkflowDocument::new(id("r4-outline-focus-path"), 0, body).unwrap();
    for (locale, width, height) in [(Locale::En, 1320., 740.), (Locale::Vi, 640., 430.)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            let mut d = Draft::new(WorkflowDraft::new(
                "Branch focus",
                EditorSession::new(document.clone()),
            ));
            d.select_view(View::Steps);
            d.selected = Some(id(OUTLINE_SELECTED));
            s.replace_document(Document::Editable(Box::new(d)), "Fixture", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
        });
        test.simulate_keystrokes("alt-o");
        outline_frame(test);
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
                s.camera,
                s.scroll.offset(),
                s.outline_nav.folded.clone(),
            )
        });
        assert!(test.debug_bounds("outline-r4-hidden-leaf").is_some());
        let focus = test.debug_bounds("outline-focus-path").unwrap();
        test.simulate_click(focus.center(), Default::default());
        outline_frame(test);
        assert!(test.debug_bounds("outline-r4-hidden-leaf").is_none());
        let selected = test.debug_bounds("outline-selected-outline-else").unwrap();
        outline_frame(test);
        let selected = test
            .debug_bounds("outline-selected-outline-else")
            .unwrap_or(selected);
        assert!(
            test.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&selected.center())
        );
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor.as_ref(), Some(&id(OUTLINE_SELECTED)));
            assert_eq!(d.workflow_bytes(), before.0);
            assert_eq!(d.editor().history_state(), before.1);
            assert_eq!(d.selected, before.2);
            assert!(s.camera == before.3 && s.scroll.offset() == before.4);
        });
        let restore = test.debug_bounds("outline-restore-path").unwrap();
        test.simulate_click(restore.center(), Default::default());
        outline_frame(test);
        assert!(test.debug_bounds("outline-r4-hidden-leaf").is_some());
        studio.read_with(test, |s, _| assert_eq!(s.outline_nav.folded, before.5));
    }
}

#[gpui::test]
fn outline_path_focus_keeps_the_exact_nested_typed_arm_with_equal_captions(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    use lensweft_editor::IfV2Condition;
    let id = |s: &str| Id::new(s).unwrap();
    let log = |s: &str| Node::Action {
        id: id(s),
        action: Action::Log {
            message: "Authored branch".into(),
        },
    };
    // Both typed Ifs and both inner Ifs share their captions, and so does
    // every step, so only the document path tells the arms apart.
    let typed = |name: &str| Node::IfV2 {
        id: id(&format!("typed-{name}")),
        condition: IfV2Condition::Literal(true),
        then_body: vec![Node::If {
            id: id(&format!("inner-{name}")),
            condition: false,
            then_body: vec![log(&format!("{name}-then-then"))],
            else_body: vec![log(&format!("{name}-then-else"))],
        }],
        else_body: vec![log(&format!("{name}-else"))],
    };
    let fixture =
        WorkflowDocument::new(id("typed-path"), 0, vec![typed("one"), typed("two")]).unwrap();
    for (locale, width, height) in [
        (Locale::En, 1440., 900.),
        (Locale::Vi, 1024., 768.),
        (Locale::Vi, 640., 430.),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            let mut d = Draft::new(WorkflowDraft::new(
                "Typed branch focus",
                EditorSession::new(fixture.clone()),
            ));
            d.select_view(View::Steps);
            d.selected = Some(id("one-then-else"));
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(d)), "Fixture", w, c);
            w.activate_window();
        });
        test.simulate_keystrokes("alt-o");
        outline_frame(test);
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
                s.outline_nav.folded.clone(),
            )
        });
        let focus = test.debug_bounds("outline-focus-path").unwrap();
        test.simulate_click(focus.center(), Default::default());
        outline_frame(test);
        outline_frame(test);
        assert!(test.debug_bounds("outline-two-then-else").is_none());
        let selected = test.debug_bounds("outline-one-then-else").unwrap();
        assert!(
            test.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&selected.center())
        );
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            for hidden in ["typed-two", "inner-two"] {
                assert!(s.outline_nav.folded.contains(&id(hidden)));
            }
            for open in ["typed-one", "inner-one"] {
                assert!(!s.outline_nav.folded.contains(&id(open)));
            }
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor.as_ref(), Some(&id("one-then-else")));
            assert_eq!(d.workflow_bytes(), before.0);
            assert_eq!(d.editor().history_state(), before.1);
            assert_eq!(d.selected, before.2);
        });
        let restore = test.debug_bounds("outline-restore-path").unwrap();
        test.simulate_click(restore.center(), Default::default());
        outline_frame(test);
        studio.read_with(test, |s, _| assert_eq!(s.outline_nav.folded, before.3));
    }
}
