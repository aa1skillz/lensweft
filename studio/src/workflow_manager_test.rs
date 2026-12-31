// GPUI supplies the window and the dialogs. The editor, file bytes, Save As
// path, and failures reopening missing or malformed files are real.
use super::*;
use crate::catalog::Locale;
use gpui::{Entity, TestAppContext, VisualTestContext, size};
use std::fs;

fn workspace(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    (studio, cx)
}

fn manager(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("workspace.manager");
    cx.simulate_keystrokes("enter");
    assert!(cx.debug_bounds("workspace-dialog").is_some());
}

#[gpui::test]
fn manager_file_and_palette_return_to_caller_and_stage_preferences(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    for locale in [Locale::En, Locale::Vi] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(false, c);
            c.notify();
        });
        cx.run_until_parked();
        cx.update(|w, c| w.focus(&studio.read(c).file_trigger.clone(), c));
        cx.simulate_keystrokes("enter home down down down enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(state.controls[0].is_focused(w));
            assert_eq!(state.rows[2].label, locale.label(Msg::NavTemplates));
        });
        cx.simulate_keystrokes("shift-tab enter");
        cx.update(|w, c| assert!(studio.read(c).file_trigger.is_focused(w)));
        for apply in [false, true] {
            manager(cx);
            cx.simulate_keystrokes("tab tab tab enter");
            assert!(cx.debug_bounds("appearance-dialog").is_some());
            if locale == Locale::Vi {
                cx.simulate_keystrokes("shift-tab");
            }
            cx.simulate_keystrokes("tab tab tab space tab tab tab tab");
            studio.read_with(cx, |s, _| assert!(!s.dark));
            cx.simulate_keystrokes(if apply { "enter" } else { "escape" });
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
                assert_eq!((s.locale, s.dark), (locale, apply));
                assert!(!s.document.editable().unwrap().is_dirty());
            });
        }
    }
}

#[gpui::test]
fn templates_cancel_retains_history_and_save_as_enters_session_switcher(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review.lwflow");
    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
    let edited = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty() && draft.editor().can_undo());
        draft.document().clone()
    });
    let review_focus = |s: &Studio| {
        let shelf = s.settings.as_ref().expect("exact Templates visit");
        assert!(shelf.back_target() == Some(Page::Manager));
        assert!(!shelf.template_details.as_ref().unwrap().expanded);
        assert!(shelf.rows[1].intent == Intent::Example(Example::Review));
        shelf.controls[1].clone()
    };
    for answer in ["Cancel", Locale::En.label(Msg::Discard)] {
        if answer == "Cancel" {
            manager(cx);
            cx.simulate_keystrokes("tab tab enter");
            repaint_workspace_visit(cx);
        }
        let opener = studio.read_with(cx, |s, _| review_focus(s));
        let review = cx.debug_bounds("workspace-row-1").unwrap();
        cx.simulate_click(review.center(), Default::default());
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(answer);
        repaint_workspace_visit(cx);
        if answer == "Cancel" {
            cx.update(|w, c| {
                let fresh = review_focus(studio.read(c));
                assert!(fresh != opener && fresh.is_rendered(w) && fresh.is_focused(w));
            });
        }
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.path().is_none() && draft.is_dirty());
            if answer == "Cancel" {
                assert!(draft.editor().can_undo());
                assert_eq!(draft.document(), &edited);
            } else {
                let expected = Example::Review.draft().unwrap();
                assert_eq!(draft.document(), expected.editor().document());
                assert_eq!(s.document.title(), expected.name());
                assert!(!draft.editor().can_undo());
            }
        });
    }
    cx.simulate_keystrokes("ctrl-s");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    let saved = fs::read(&path).unwrap();
    let expected = path.canonicalize().unwrap();
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.recent_workflows.as_slice(),
            std::slice::from_ref(&expected)
        );
        assert!(!s.document.editable().unwrap().is_dirty());
    });
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("workspace.templates");
    cx.simulate_keystrokes("enter enter");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.document().body().is_empty() && draft.path().is_none() && draft.is_dirty());
    });
    manager(cx);
    cx.simulate_keystrokes("tab tab enter");
    cx.simulate_prompt_answer(Locale::En.label(Msg::Discard));
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.path(), Some(expected.as_path()));
        assert!(!s.document.editable().unwrap().is_dirty());
        assert_eq!(s.recent_workflows.len(), 1);
    });
    assert_eq!(fs::read(path).unwrap(), saved);
}

// The two multi-visit tests retain a Manager after Cancel or a failed load.
// Use the same real Palette command on each fresh visit, with actual TestApp frames.
fn repaint_workspace_visit(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.simulate_next_frame(c);
        w.refresh();
        w.draw(c).clear(c);
    });
    cx.run_until_parked();
}

fn manager_from_workbench(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    cx.update(|w, _| w.activate_window());
    repaint_workspace_visit(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.settings.is_none() && s.palette.is_none());
        let caller = s.file_trigger.clone();
        assert!(caller.is_rendered(w));
        w.focus(&caller, c);
    });
    cx.simulate_keystrokes("ctrl-k");
    repaint_workspace_visit(cx);
    studio.read_with(cx, |s, _| assert!(s.palette.is_some()));
    cx.simulate_input("workspace.manager");
    repaint_workspace_visit(cx);
    cx.simulate_keystrokes("enter");
    repaint_workspace_visit(cx);
    assert!(cx.debug_bounds("workspace-dialog").is_some());
}

fn close_retained_manager(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    path: &std::path::Path,
) {
    repaint_workspace_visit(cx);
    assert!(cx.debug_bounds("workspace-dialog").is_some());
    cx.update(|w, c| {
        let s = studio.read(c);
        let state = s.settings.as_ref().expect("retained Manager");
        assert!(state.manager_view().unwrap().current(s));
        let index = state
            .rows
            .iter()
            .position(|row| matches!(&row.intent, Intent::Recent(current) if current == path))
            .expect("retained exact Recent path");
        assert!(state.controls[index].is_rendered(w) && state.controls[index].is_focused(w));
    });
    cx.simulate_keystrokes("escape");
    repaint_workspace_visit(cx);
    studio.read_with(cx, |s, _| assert!(s.settings.is_none() && !s.file_busy));
}

#[gpui::test]
fn recent_files_are_bounded_and_revalidated_before_replacing_a_draft(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    let dir = tempfile::tempdir().unwrap();
    for i in 0..RECENT_LIMIT + 1 {
        let path = dir.path().join(format!("{i}.lwflow"));
        Draft::sample().save_as(&path).unwrap();
        cx.update(|w, c| studio.update(c, |s, c| s.load_fixture(path, w, c)));
    }
    let recent = studio.read_with(cx, |s, _| {
        assert_eq!(s.recent_workflows.len(), RECENT_LIMIT);
        assert_eq!(s.document.path(), Some(s.recent_workflows[0].as_path()));
        s.recent_workflows[1].clone()
    });
    cx.simulate_keystrokes("a l o g enter x enter");
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    for missing in [false, true] {
        manager_from_workbench(&studio, cx);
        if missing {
            fs::remove_file(&recent).unwrap();
        } else {
            fs::write(&recent, b"not a workflow").unwrap();
        }
        cx.simulate_keystrokes("tab tab enter");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(Locale::En.label(Msg::Discard));
        repaint_workspace_visit(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.error && !s.file_busy && draft.is_dirty() && draft.editor().can_undo());
            assert_eq!(draft.document(), &before);
            assert_eq!(s.recent_workflows[1], recent);
            let state = s.settings.as_ref().expect("Open refusal restores Manager");
            assert_eq!(
                state.manager_view().unwrap().failed_recent.as_deref(),
                Some(recent.as_path())
            );
        });
        close_retained_manager(&studio, cx, &recent);
    }
}

#[gpui::test]
fn workspace_journey_back_refocuses_parent_row_at_compact_sizes(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    for (locale, width, height) in [(Locale::En, 640., 430.), (Locale::Vi, 352., 320.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                s.locale = locale;
                w.focus(&s.file_trigger, c);
                c.notify();
            });
        });
        manager(cx);
        cx.simulate_keystrokes("tab tab tab tab enter tab tab tab enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let dialog = s.settings.as_ref().unwrap();
            assert_eq!(dialog.back_target().map(Page::title), Some(Msg::Welcome));
            assert!(dialog.controls[0].is_focused(w));
            let a11y: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let back_name = format!(
                "{} · {}",
                locale.label(Msg::Back),
                locale.label(Msg::Welcome)
            );
            assert!(
                a11y["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["label"] == back_name)
            );
        });
        let shell = cx.debug_bounds("workspace-dialog").unwrap();
        for id in ["workspace-back", "workspace-close"] {
            let rect = cx.debug_bounds(id).unwrap();
            assert!(rect.left() >= shell.left() && rect.right() <= shell.right());
            assert!(rect.top() >= shell.top() && rect.bottom() <= shell.bottom());
        }

        // Shift+Tab first reaches Close, then Back. Back returns exactly to
        // Templates in Welcome instead of resetting to Start blank.
        cx.simulate_keystrokes("shift-tab shift-tab enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let dialog = s.settings.as_ref().unwrap();
            assert!(dialog.controls[3].is_focused(w));
            assert_eq!(dialog.back_target().map(Page::title), Some(Msg::Manager));
        });
        cx.simulate_keystrokes("tab enter tab tab tab tab tab tab enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("about-dialog").is_some());
        assert!(cx.debug_bounds("workspace-back").is_some());

        // About is still localized and keyboard-operable when nested.
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let dialog = s.settings.as_ref().unwrap();
            assert!(dialog.controls[6].is_focused(w));
            assert_eq!(dialog.back_target().map(Page::title), Some(Msg::Welcome));
        });
        cx.simulate_keystrokes("shift-tab enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("execution-settings-dialog").is_some());
        // Closing ordinary Settings preserves its external caller contract.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
            assert!(!s.document.editable().unwrap().editor().can_undo());
        });
    }
}

#[gpui::test]
fn workspace_journey_starts_blank_edits_saves_and_reopens_the_real_file(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("first-workflow.lwflow");
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("help.welcome");
    cx.simulate_keystrokes("enter tab tab tab enter enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(s.settings.is_none() && draft.is_dirty() && draft.path().is_none());
        assert!(draft.document().body().is_empty());
    });

    cx.simulate_keystrokes("a l o g enter x enter");
    cx.run_until_parked();
    let authored = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().body().len(), 1);
        assert!(draft.editor().can_undo());
        draft.document().clone()
    });
    cx.simulate_keystrokes("ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    let saved = fs::read(&path).unwrap();
    let expected = path.canonicalize().unwrap();
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    manager(cx);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.path(), Some(expected.as_path()));
        assert_eq!(draft.document(), &authored);
        assert!(!draft.is_dirty() && !draft.editor().can_undo());
        assert_eq!(
            s.recent_workflows.as_slice(),
            std::slice::from_ref(&expected)
        );
        assert!(
            s.settings
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .all(|item| !matches!(item.intent, Intent::Recent(_)))
        );
        assert!(s.settings.as_ref().unwrap().back_target().is_none());
        assert!(s.test_panel.is_none());
    });
    assert_eq!(fs::read(path).unwrap(), saved);
}

#[gpui::test]
fn template_save_and_continue_waits_for_successful_save_as(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    let dir = tempfile::tempdir().unwrap();
    let occupied = dir.path().join("occupied.lwflow");
    let saved = dir.path().join("original-draft.lwflow");
    fs::write(&occupied, "keep exactly").unwrap();
    cx.simulate_keystrokes("a l o g enter x enter");
    let original = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty() && d.editor().can_undo());
        (
            d.document().clone(),
            d.selected.clone(),
            d.editor().history_state(),
        )
    });

    for (i, (locale, response, path)) in [
        (Locale::En, "Save", None),
        (Locale::Vi, "Lưu", Some(occupied.clone())),
        (Locale::Vi, "Lưu", Some(saved.clone())),
    ]
    .into_iter()
    .enumerate()
    {
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("workspace.templates");
        cx.simulate_keystrokes("enter enter");
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(response);
        cx.run_until_parked();
        assert!(cx.did_prompt_for_new_path());
        assert!(!cx.simulate_close());
        assert!(!cx.has_pending_prompt());
        cx.simulate_new_path_selection(|_| path);
        cx.run_until_parked();
        assert_eq!(fs::read_to_string(&occupied).unwrap(), "keep exactly");
        studio.read_with(cx, |s, _| {
            assert!(!s.file_busy);
            let d = s.document.editable().unwrap();
            if i < 2 {
                assert_eq!(d.document(), &original.0);
                assert_eq!(d.selected, original.1);
                assert_eq!(d.editor().history_state(), original.2);
                assert!(d.path().is_none() && d.is_dirty());
                assert!(s.recent_workflows.is_empty());
                assert_eq!(s.error, i == 1);
            } else {
                assert!(d.document().body().is_empty());
                assert!(d.path().is_none() && d.is_dirty());
                assert!(!d.editor().can_undo() && !s.error);
                assert_eq!(
                    s.recent_workflows.as_slice(),
                    [fs::canonicalize(&saved).unwrap()]
                );
            }
        });
    }
    let saved_document = Document::open(saved).unwrap();
    assert_eq!(saved_document.editable().unwrap().document(), &original.0);
}

#[gpui::test]
fn appearance_back_discards_staging_and_restores_the_exact_workspace_row(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    let source = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.editor().history_state())
    });
    for (locale, width, height, parent, row) in [
        (Locale::En, 640., 430., Page::Manager, 3),
        (Locale::Vi, 352., 320., Page::Resources, 4),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                s.locale = locale;
                s.apply_theme(false, c);
                w.focus(&s.file_trigger, c);
                c.notify();
            });
        });
        manager(cx);
        if parent == Page::Resources {
            cx.simulate_keystrokes("tab tab tab tab tab enter tab tab tab tab enter");
        } else {
            cx.simulate_keystrokes("tab tab tab enter");
        }
        cx.run_until_parked();
        assert!(cx.debug_bounds("appearance-dialog").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert_eq!(state.back_target().map(Page::title), Some(parent.title()));
            assert!(state.controls[locale.index()].is_focused(w));
        });

        // Change the staged theme through the rendered Dark option. Move
        // through the real appearance actions to the new, final Back item.
        cx.simulate_keystrokes(if locale == Locale::En {
            "tab tab tab space"
        } else {
            "tab tab space"
        });
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.as_ref().unwrap().controls[3].is_focused(w));
            assert!(!s.dark);
        });
        cx.simulate_keystrokes("tab tab tab tab tab");
        cx.run_until_parked();
        let shell = cx.debug_bounds("appearance-dialog").unwrap();
        let back = cx.debug_bounds("workspace-back").unwrap();
        assert!(back.left() >= shell.left() && back.right() <= shell.right());
        assert!(back.top() >= shell.top() && back.bottom() <= shell.bottom());
        cx.update(|w, c| {
            let s = studio.read(c);
            let settings = s.settings.as_ref().unwrap();
            assert!(settings.controls.last().unwrap().is_focused(w));
            let a11y: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = format!(
                "{} · {}",
                locale.label(Msg::Back),
                locale.label(parent.title())
            );
            assert!(
                a11y["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["label"] == label)
            );
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("appearance-dialog").is_none());
        assert!(cx.debug_bounds("workspace-dialog").is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(state.controls[row].is_focused(w));
            assert!(matches!(state.rows[row].intent, Intent::Settings));
            assert!(!s.dark);
            assert_eq!(
                state.back_target().map(Page::title),
                (parent == Page::Resources).then_some(Msg::Manager)
            );
        });

        // Reenter and Apply without changing anything; the prior stage must
        // not be restored implicitly. The ordinary caller receives focus.
        cx.simulate_keystrokes(if locale == Locale::En {
            "enter shift-tab shift-tab enter"
        } else {
            "enter shift-tab shift-tab shift-tab enter"
        });
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
            assert_eq!((s.locale, s.dark), (locale, false));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), source.0);
            assert_eq!(draft.editor().history_state(), source.1);
        });
    }
}

fn duplicate_workflows(base: &std::path::Path) -> [PathBuf; 2] {
    ["East", "West"].map(|name| {
        let dir = base.join(name);
        fs::create_dir(&dir).unwrap();
        let path = dir.join("Đơn hàng.lwflow");
        Draft::sample().save_as(&path).unwrap();
        path.canonicalize().unwrap()
    })
}

#[gpui::test]
fn manager_find_arrows_stay_on_the_exact_result_or_query_without_dismissing(
    cx: &mut TestAppContext,
) {
    let (studio, test) = workspace(cx);
    let first = PathBuf::from("/dot6-metadata-only/north/same-workflow.lwflow");
    let last = PathBuf::from("/dot6-metadata-only/south/same-workflow.lwflow");
    let snapshot = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected_node().cloned(),
            draft.path().map(PathBuf::from),
            s.recent_workflows.clone(),
        )
    };
    for (locale, width, height) in [(Locale::En, 1100., 720.), (Locale::Vi, 352., 320.)] {
        test.simulate_resize(size(px(width), px(height)));
        let (session, before) = studio.update_in(test, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            s.recent_workflows = vec![first.clone(), last.clone()];
            w.activate_window();
            w.focus(&s.search_trigger, app);
            app.notify();
            (s.document_session.clone(), snapshot(s))
        });
        repaint_workspace_visit(test);
        manager(test);
        test.simulate_keystrokes("ctrl-f");
        test.simulate_input("same-workflow");
        test.simulate_keystrokes("left");
        repaint_workspace_visit(test);
        let query = studio.read_with(test, |s, c| {
            let state = s.settings.as_ref().unwrap();
            let find = state.manager_view().unwrap().search.as_ref().unwrap();
            assert!(find.committed(c));
            assert_eq!(state.rows.len(), 3);
            find.input.clone()
        });

        test.simulate_keystrokes("enter down down");
        repaint_workspace_visit(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(
                state.controls[2].is_focused(w) && state.controls[2].is_rendered(w),
                "MANAGER_FIND_LAST_RESULT_ARROW_ESCAPED_TO_CLOSE"
            );
            assert!(state.rows[2].intent == Intent::Recent(last.clone()));
            let mut row = state.scroll.bounds_for_item(2).unwrap();
            row.origin += state.scroll.offset();
            let aperture = state.scroll.bounds();
            assert!(
                row.top() >= aperture.top() - px(1.) && row.bottom() <= aperture.bottom() + px(1.)
            );
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
        });

        // Tab is a deliberate transition to Close; an Arrow there is not
        // silently reinterpreted as a request to select a different result.
        test.simulate_keystrokes("tab down");
        repaint_workspace_visit(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(state.controls.last().unwrap().is_focused(w));
        });
        test.simulate_keystrokes("shift-tab up");
        repaint_workspace_visit(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(state.controls[1].is_focused(w));
            assert!(state.rows[1].intent == Intent::Recent(first.clone()));
        });
        test.simulate_keystrokes("up");
        repaint_workspace_visit(test);
        test.update(|w, c| assert!(query.focus_handle(c).is_focused(w)));
        test.simulate_input("X");
        repaint_workspace_visit(test);
        assert!(test.debug_bounds("manager-no-matches").is_some());
        test.simulate_keystrokes("down up");
        repaint_workspace_visit(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let find = state.manager_view().unwrap().search.as_ref().unwrap();
            assert!(query == find.input && query.focus_handle(c).is_focused(w));
            assert_eq!(query.read(c).value(), "same-workfloXw");
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            assert!(!s.file_busy && s.open_file_request.is_none());
        });
        assert!(
            !test.did_prompt_for_paths()
                && !test.did_prompt_for_new_path()
                && !test.has_pending_prompt()
        );
        test.simulate_keystrokes("escape");
        repaint_workspace_visit(test);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn manager_browse_pages_exact_recent_rows_without_opening_a_workflow(cx: &mut TestAppContext) {
    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_resize(size(px(width), px(height)));
        cx.simulate_accessibility_activation();
        // Known in-memory Recent paths are enough; no file or chooser is
        // needed to move focus through the document list.
        let paths = (0..RECENT_LIMIT)
            .map(|i| PathBuf::from(format!("synthetic_{i}/Same flow.lwflow")))
            .collect::<Vec<_>>();
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let before = studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.recent_workflows = paths.clone();
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            snapshot(s)
        });
        repaint_workspace_visit(cx);
        manager(cx);
        repaint_workspace_visit(cx);
        let current = |cx: &mut VisualTestContext| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let state = s.settings.as_ref().unwrap();
                assert!(state.manager_view().unwrap().search.is_none());
                assert!(!s.file_busy && s.open_file_request.is_none());
                assert_eq!(snapshot(s), before);
                let index = state
                    .rows
                    .iter()
                    .zip(&state.controls)
                    .position(|(_, focus)| focus.is_rendered(w) && focus.is_focused(w))
                    .expect("native document-row focus");
                let mut row = state.scroll.bounds_for_item(index).unwrap();
                row.origin += state.scroll.offset();
                let aperture = state.scroll.bounds();
                assert!(row.top() >= aperture.top() - px(1.));
                assert!(row.bottom() <= aperture.bottom() + px(1.));
                (index, state.rows[index].intent.clone())
            })
        };
        assert!(current(cx).1 == Intent::Close);
        cx.simulate_keystrokes("pagedown");
        repaint_workspace_visit(cx);
        let (after_page, picked) = current(cx);
        let Intent::Recent(picked) = picked else {
            panic!("MANAGER_BROWSE_PAGE_DOWN_DID_NOT_REACH_A_DOCUMENT");
        };
        assert!(paths.contains(&picked));
        if locale == Locale::Vi {
            assert_ne!(Some(&picked), paths.last(), "compact PageDown is not End");
        }
        cx.simulate_keystrokes("pageup");
        repaint_workspace_visit(cx);
        assert!(current(cx).0 < after_page);

        cx.simulate_keystrokes("end");
        repaint_workspace_visit(cx);
        assert!(current(cx).1 == Intent::Recent(paths.last().unwrap().clone()));
        cx.simulate_keystrokes("home");
        repaint_workspace_visit(cx);
        assert!(current(cx).1 == Intent::Close);
        cx.simulate_keystrokes("tab");
        repaint_workspace_visit(cx);
        assert!(current(cx).1 == Intent::Open);
        cx.simulate_keystrokes("pagedown end");
        repaint_workspace_visit(cx);
        assert!(
            current(cx).1 == Intent::Open,
            "utility rows retain their focus"
        );
        assert!(
            !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path() && !cx.has_pending_prompt()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn manager_find_pages_exact_matches_without_editing_query_or_opening_workflow(
    tc: &mut TestAppContext,
) {
    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = workspace(tc);
        cx.simulate_resize(size(px(width), px(height)));
        let matches = (0..RECENT_LIMIT - 1)
            .map(|i| PathBuf::from(format!("region_{i}/R3 Match.lwflow")))
            .collect::<Vec<_>>();
        let hidden = PathBuf::from("excluded/Not in projection.lwflow");
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let before = studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.recent_workflows = matches.clone();
            s.recent_workflows.insert(1, hidden.clone());
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            snapshot(s)
        });
        repaint_workspace_visit(cx);
        manager(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("MATCH");
        cx.simulate_keystrokes("left");
        repaint_workspace_visit(cx);
        let query = studio.read_with(cx, |s, _| {
            let state = s.settings.as_ref().unwrap();
            assert_eq!(
                state
                    .rows
                    .iter()
                    .filter_map(|item| match &item.intent {
                        Intent::Recent(path) => Some(path.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                matches
            );
            state
                .manager_view()
                .unwrap()
                .search
                .as_ref()
                .unwrap()
                .input
                .clone()
        });
        cx.simulate_keystrokes("pagedown");
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            assert!(query.focus_handle(c).is_focused(w));
            assert_eq!(query.read(c).value(), "MATCH");
        });
        cx.simulate_keystrokes("down");
        repaint_workspace_visit(cx);

        let focused = |cx: &mut VisualTestContext| {
            cx.update(|w, c| {
                let s = studio.read(c);
                assert_eq!(snapshot(s), before);
                assert!(!s.file_busy && s.open_file_request.is_none());
                let state = s.settings.as_ref().unwrap();
                let live = state.manager_view().unwrap().search.as_ref().unwrap();
                assert_eq!(live.input, query);
                assert_eq!(live.query, "MATCH");
                let index = state
                    .rows
                    .iter()
                    .zip(&state.controls)
                    .position(|(_, focus)| focus.is_focused(w) && focus.is_rendered(w))
                    .expect("a current Find row has focus");
                let Intent::Recent(path) = &state.rows[index].intent else {
                    panic!("paging Find can never target an action or the query");
                };
                let mut row = state.scroll.bounds_for_item(index).unwrap();
                row.origin += state.scroll.offset();
                let aperture = state.scroll.bounds();
                assert!(row.top() >= aperture.top() - px(1.));
                assert!(row.bottom() <= aperture.bottom() + px(1.));
                matches
                    .iter()
                    .position(|candidate| candidate == path)
                    .unwrap()
            })
        };
        assert_eq!(focused(cx), 0);
        cx.simulate_keystrokes("pagedown");
        repaint_workspace_visit(cx);
        let after_first_page = focused(cx);
        assert!(
            after_first_page > 0,
            "MANAGER_FIND_PAGE_DID_NOT_REACH_A_LATER_MATCH"
        );
        if locale == Locale::Vi {
            assert!(
                after_first_page < matches.len() - 1,
                "compact PageDown is not End"
            );
        }
        for _ in 0..matches.len() {
            cx.simulate_keystrokes("pagedown");
            repaint_workspace_visit(cx);
        }
        assert_eq!(focused(cx), matches.len() - 1);
        cx.simulate_keystrokes("pageup");
        repaint_workspace_visit(cx);
        assert!(focused(cx) < matches.len() - 1);
        cx.simulate_keystrokes("ctrl-f");
        repaint_workspace_visit(cx);
        cx.update(|w, c| assert!(query.focus_handle(c).is_focused(w)));
        cx.simulate_input("X");
        repaint_workspace_visit(cx);
        studio.read_with(cx, |s, app| {
            assert_eq!(query.read(app).value(), "MATCXH");
            assert_eq!(snapshot(s), before);
        });
        assert!(
            !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path() && !cx.has_pending_prompt()
        );
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
    }
}

#[gpui::test]
fn manager_find_edges_focus_exact_visible_results_and_restore_caret(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let paths = duplicate_workflows(dir.path());
    let (studio, cx) = workspace(cx);
    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.recent_workflows = paths.to_vec();
            w.activate_window();
            c.notify();
        });
        manager(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("DON HANG");
        cx.simulate_keystrokes("left");
        cx.run_until_parked();
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                s.recent_workflows.clone(),
            )
        };
        let (input, before) = studio.read_with(cx, |s, _| {
            let input = s
                .settings
                .as_ref()
                .unwrap()
                .manager_view()
                .unwrap()
                .search
                .as_ref()
                .unwrap()
                .input
                .clone();
            (input, snapshot(s))
        });
        for (key, expected) in [
            ("alt-end", &paths[1]),
            ("alt-home", &paths[0]),
            ("alt-end", &paths[1]),
        ] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let state = s.settings.as_ref().unwrap();
                let index = state
                    .rows
                    .iter()
                    .position(|row| matches!(&row.intent, Intent::Recent(path) if path == expected))
                    .unwrap();
                assert!(
                    state.controls[index].is_focused(w) && state.controls[index].is_rendered(w)
                );
                let mut at = state.scroll.bounds_for_item(index).unwrap();
                at.origin += state.scroll.offset();
                let aperture = state.scroll.bounds();
                assert!(
                    at.top() >= aperture.top() - px(1.)
                        && at.bottom() <= aperture.bottom() + px(1.)
                );
                assert!(!s.file_busy && s.open_file_request.is_none());
                assert_eq!(snapshot(s), before);
            });
        }
        cx.simulate_keystrokes("ctrl-f");
        cx.update(|w, c| assert!(input.focus_handle(c).is_focused(w)));
        cx.simulate_input("X");
        cx.run_until_parked();
        studio.read_with(cx, |_, app| {
            assert_eq!(input.read(app).value(), "DON HANXG");
        });
        cx.simulate_keystrokes("alt-end");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(input.focus_handle(c).is_focused(w));
            assert_eq!(snapshot(s), before);
        });
        assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn manager_find_count_tracks_exact_duplicates_and_preserves_search_focus(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let paths = duplicate_workflows(dir.path());
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        let compact = locale == Locale::Vi;
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(compact, c);
            s.recent_workflows = paths.to_vec();
            w.activate_window();
            c.notify();
        });
        manager(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        assert!(cx.debug_bounds("manager-find-result-count").is_none());
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                s.recent_workflows.clone(),
            )
        };
        let (input, session, before) = studio.read_with(cx, |s, _| {
            let search = s
                .settings
                .as_ref()
                .unwrap()
                .manager_view()
                .unwrap()
                .search
                .as_ref()
                .unwrap();
            (
                search.input.clone(),
                s.document_session.clone(),
                snapshot(s),
            )
        });
        for (query, expected, spoken) in [
            (
                "DON HANG".to_owned(),
                paths.as_slice(),
                if compact {
                    "2 quy trình phù hợp"
                } else {
                    "2 matching workflows"
                },
            ),
            (
                paths[1].to_string_lossy().into_owned(),
                &paths[1..],
                if compact {
                    "1 quy trình phù hợp"
                } else {
                    "1 matching workflow"
                },
            ),
        ] {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(&query);
            cx.run_until_parked();
            let count = cx
                .debug_bounds("manager-find-result-count")
                .expect("Manager must expose the number of exact results");
            let find = cx.debug_bounds("manager-find").unwrap();
            let shell = cx.debug_bounds("workspace-dialog").unwrap();
            assert!(
                count.size.width > px(0.)
                    && count.left() >= shell.left()
                    && count.right() <= find.left()
            );
            cx.update(|w, c| {
                let s = studio.read(c);
                let state = s.settings.as_ref().unwrap();
                let search = state.manager_view().unwrap().search.as_ref().unwrap();
                assert_eq!(search.query, query);
                assert!(input == search.input && input.focus_handle(c).is_focused(w));
                let found = state.rows.iter().filter_map(|row| match &row.intent {
                    Intent::Recent(path) => Some(path),
                    _ => None,
                });
                assert!(found.eq(expected.iter()));
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert_eq!(
                    tree["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .filter(|n| n["aria"]["role"] == "Status" && n["aria"]["label"] == spoken)
                        .count(),
                    1
                );
                assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
                assert!(!s.file_busy && s.open_file_request.is_none());
            });
        }
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("no such recent workflow 714623");
        cx.run_until_parked();
        assert!(cx.debug_bounds("manager-find-result-count").is_none());
        assert!(cx.debug_bounds("manager-no-matches").is_some());
        assert!(cx.debug_bounds("manager-find-clear").is_some());
        assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn manager_search_opens_exact_duplicate_and_does_not_activate_from_text(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let paths = duplicate_workflows(root.path());
    let (studio, cx) = workspace(cx);
    studio.update(cx, |s, _| s.recent_workflows = paths.to_vec());
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    assert!(cx.debug_bounds("manager-query").is_some());
    cx.simulate_input("DON HANG");
    cx.simulate_keystrokes("enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        let state = s.settings.as_ref().unwrap();
        assert_eq!(state.rows.len(), 3);
        assert_eq!(state.rows[1].label, state.rows[2].label);
        assert_ne!(state.rows[1].detail, state.rows[2].detail);
        for (row, path) in state.rows[1..].iter().zip(&paths) {
            assert!(matches!(&row.intent, Intent::Recent(p) if p == path));
        }
        assert!(state.controls[1].is_focused(w));
        assert!(s.document.path().is_none());
    });
    cx.simulate_keystrokes("down up down space");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert!(s.settings.is_none());
        assert_eq!(s.document.path(), Some(paths[1].as_path()));
        assert_eq!(s.recent_workflows, [paths[1].clone(), paths[0].clone()]);
    });
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("ĐƠN HÀNG");
    studio.read_with(cx, |s, _| {
        let rows = &s.settings.as_ref().unwrap().rows;
        // A recent entry for the active workflow is never a reopen target.
        assert_eq!(
            rows.iter()
                .filter(|r| matches!(r.intent, Intent::Recent(_)))
                .count(),
            1
        );
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("East");
    let target = cx.debug_bounds("workspace-row-1").unwrap();
    cx.simulate_click(target.center(), Default::default());
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.path(), Some(paths[0].as_path()))
    });
}

#[gpui::test]
fn manager_search_compact_empty_state_space_cancel_and_restore(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    for (locale, width, height, dark) in [
        (Locale::En, 640., 430., false),
        (Locale::Vi, 352., 320., true),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.file_trigger, c);
                c.notify();
            })
        });
        manager(cx);
        let trigger = cx.debug_bounds("manager-find").unwrap();
        cx.simulate_click(trigger.center(), Default::default());
        cx.simulate_input("zznever");
        cx.simulate_keystrokes("space");
        cx.simulate_input("matched");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let search = state.manager_view().unwrap().search.as_ref().unwrap();
            assert_eq!(search.query, "zznever matched");
            assert_eq!(state.rows.len(), 1);
            assert!(state.controls[1].is_focused(w));
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["label"] == locale.label(NO_MATCH))
            );
        });
        let shell = cx.debug_bounds("workspace-dialog").unwrap();
        for name in [
            "manager-find",
            "manager-query",
            "manager-no-matches",
            "workspace-close",
        ] {
            let bounds = cx.debug_bounds(name).unwrap();
            assert!(
                bounds.left() >= shell.left() && bounds.right() <= shell.right(),
                "{name}"
            );
            assert!(
                bounds.top() >= shell.top() && bounds.bottom() <= shell.bottom(),
                "{name}"
            );
        }
        cx.simulate_keystrokes("shift-tab tab");
        cx.update(|w, c| {
            assert!(studio.read(c).settings.as_ref().unwrap().controls[1].is_focused(w))
        });
        cx.simulate_keystrokes("shift-tab escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
            assert_eq!((s.locale, s.dark), (locale, dark));
        });
    }
}

#[gpui::test]
fn manager_find_clear_recovers_same_input_without_opening(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1320.), px(820.))
        });
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(compact, c);
            w.activate_window();
            c.notify();
        });
        manager(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("zz chưa có 😀");
        cx.run_until_parked();
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let (before, session, input) = studio.read_with(cx, |s, _| {
            let settings = s.settings.as_ref().unwrap();
            assert_eq!(settings.rows.len(), 1);
            let input = settings
                .manager_view()
                .unwrap()
                .search
                .as_ref()
                .unwrap()
                .input
                .clone();
            (snapshot(s), s.document_session.clone(), input)
        });
        let clear = cx
            .debug_bounds("manager-find-clear")
            .expect("a real Clear recovery target");
        if compact {
            cx.simulate_click(clear.center(), Modifiers::default());
        } else {
            cx.simulate_keystrokes("ctrl-shift-backspace");
        }
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let settings = s.settings.as_ref().unwrap();
            let search = settings.manager_view().unwrap().search.as_ref().unwrap();
            assert!(search.query.is_empty() && input == search.input);
            assert!(input.focus_handle(c).is_focused(w));
            assert!(settings.rows.len() > 1);
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            assert!(!s.file_busy && s.open_file_request.is_none());
        });
        assert!(cx.debug_bounds("manager-find-clear").is_none());
        assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_paths());
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn manager_search_refuses_repaint_reorder_and_reopened_dialog(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let paths = duplicate_workflows(root.path());
    let (studio, cx) = workspace(cx);
    studio.update(cx, |s, _| s.recent_workflows = paths.to_vec());
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("don");
    let (old, close, target) = studio.read_with(cx, |s, _| {
        let state = s.settings.as_ref().unwrap();
        (
            state.controls[1].clone(),
            state.controls[3].clone(),
            state.rows[1].intent.clone(),
        )
    });
    cx.simulate_input("x");
    cx.simulate_keystrokes("backspace");
    cx.update(|w, c| {
        studio.update(c, |s, c| {
            let current = s.settings.as_ref().unwrap().controls[1].clone();
            assert!(old != current);
            s.choose_workspace_control(1, &old, Some(&target), w, c);
            s.choose_workspace_control(3, &close, None, w, c);
            s.choose_workspace_control(1, &current, Some(&Intent::Recent(paths[1].clone())), w, c);
            assert!(s.settings.is_some());
            assert!(s.document.path().is_none());
            s.recent_workflows.swap(0, 1);
        })
    });
    cx.simulate_keystrokes("tab enter");
    studio.read_with(cx, |s, _| {
        assert!(s.settings.is_some() && s.document.path().is_none())
    });
    cx.simulate_keystrokes("escape");
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("don");
    cx.update(|w, c| {
        studio.update(c, |s, c| {
            s.choose_workspace_control(1, &old, Some(&target), w, c);
            s.choose_workspace_control(3, &close, None, w, c);
            assert!(s.settings.is_some());
            s.document_session = Rc::new(());
        })
    });
    cx.simulate_keystrokes("tab enter");
    studio.read_with(cx, |s, _| {
        assert!(s.settings.is_some() && s.document.path().is_none())
    });
    cx.simulate_keystrokes("escape");
}

#[gpui::test]
fn manager_search_dirty_cancel_and_save_continue_use_real_open_path(cx: &mut TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let paths = duplicate_workflows(root.path());
    let saved = root.path().join("saved.lwflow");
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, _| s.recent_workflows = paths.to_vec());
    cx.simulate_keystrokes("a l o g enter x enter");
    let before = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty() && d.editor().can_undo());
        (
            d.document().clone(),
            d.editor().history_state(),
            d.selected.clone(),
        )
    });
    for answer in ["Cancel", "Save"] {
        manager_from_workbench(&studio, cx);
        cx.simulate_keystrokes("ctrl-f");
        repaint_workspace_visit(cx);
        cx.simulate_input("west");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("tab enter");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(answer);
        repaint_workspace_visit(cx);
        if answer == "Cancel" {
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.document(), &before.0);
                assert_eq!(d.editor().history_state(), before.1);
                assert_eq!(d.selected, before.2);
                assert!(d.is_dirty() && d.editor().can_undo());
                let state = s.settings.as_ref().expect("Cancel restores Manager");
                assert_eq!(
                    state.manager_view().unwrap().search.as_ref().unwrap().query,
                    "west"
                );
            });
            close_retained_manager(&studio, cx, &paths[1]);
        } else {
            assert!(cx.did_prompt_for_new_path());
            cx.simulate_new_path_selection(|_| Some(saved.clone()));
            cx.run_until_parked();
            let reopened = Document::open(saved.clone()).unwrap();
            assert_eq!(reopened.editable().unwrap().document(), &before.0);
            studio.read_with(cx, |s, _| {
                assert_eq!(s.document.path(), Some(paths[1].as_path()));
                assert!(!s.document.editable().unwrap().editor().can_undo());
            });
        }
    }
}

#[gpui::test]
fn manager_search_refuses_last_frame_during_live_takeover(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("view.live_execution");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("live-presentation").is_some());
    // Hold the real, source-free Summary to exercise a same-frame takeover.
    let panel = studio.update_in(cx, |s, w, c| {
        s.open_manager(w, c);
        assert!(s.settings.is_none());
        let panel = s.live_presentation.take().unwrap();
        w.focus(&s.focus, c);
        c.notify();
        panel
    });
    cx.run_until_parked();
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    studio.update_in(cx, move |s, w, c| {
        let settings = s.settings.as_ref().unwrap();
        let query = settings.controls[0].clone();
        let current = settings.controls[1].clone();
        assert!(query.is_focused(w) && current.is_rendered(w));
        s.live_presentation = Some(panel);
        let owner = s.live_summary_recovery_focus().unwrap();
        w.focus(&owner, c);
        s.start_manager_search(&query, w, c);
        s.choose_workspace_control(1, &current, Some(&Intent::Close), w, c);
        assert!(owner.is_focused(w) && s.settings.is_some());
        c.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("live-presentation").is_some());
    assert!(cx.debug_bounds("workspace-dialog").is_none());
}

#[gpui::test]
fn campaign02_manager_direct_create_and_dirty_cancel(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("a l o g enter x enter");
    cx.run_until_parked();
    let prepared = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty() && draft.editor().can_undo());
        (
            s.document_session.clone(),
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected.clone(),
        )
    });
    for (locale, dark, width, height, names) in [
        (
            Locale::En,
            false,
            640.,
            430.,
            ["Create workflow", "New workflow", "Start blank"],
        ),
        (
            Locale::Vi,
            true,
            352.,
            320.,
            ["Tạo workflow", "Tạo quy trình", "Quy trình trống"],
        ),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                s.locale = locale;
                s.apply_theme(dark, c);
                w.focus(&s.file_trigger, c);
                c.notify();
            });
        });
        cx.run_until_parked();
        manager(cx);
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());
        let found = cx.update(|w, _| {
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter(|n| n["aria"]["role"] == "Button")
                .filter_map(|n| n["aria"]["label"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        });
        assert!(
            found
                .iter()
                .any(|label| label.contains(locale.label(Msg::NavTemplates))),
            "existing Templates route disappeared"
        );
        assert!(
            found.iter().any(|label| names.contains(&label.as_str())),
            "S01→S02 missing direct mounted Create workflow control; Manager buttons={found:?}"
        );

        let shell = cx.debug_bounds("workspace-dialog").unwrap();
        let create = cx
            .debug_bounds("manager-create-workflow")
            .expect("direct CTA must expose its exact TestApp selector");
        assert!(create.size.width > px(0.) && create.size.height > px(0.));
        assert!(create.left() >= shell.left() && create.right() <= shell.right());
        assert!(create.top() >= shell.top() && create.bottom() <= shell.bottom());
        cx.simulate_click(create.center(), Default::default());
        cx.run_until_parked();
        assert!(
            cx.has_pending_prompt(),
            "direct Create must reach dirty confirmation without navigating to Templates"
        );
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt());
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(s.settings.is_none() && s.file_trigger.is_focused(w));
            assert!(std::rc::Rc::ptr_eq(&prepared.0, &s.document_session));
            assert_eq!(draft.workflow_bytes(), prepared.1);
            assert_eq!(draft.editor().history_state(), prepared.2);
            assert_eq!(draft.selected, prepared.3);
            assert!(draft.is_dirty() && draft.editor().can_undo());
            assert!(!s.file_busy && s.test_panel.is_none());
        });
    }

    // Positive control: a fresh explicit selection may open a new editor,
    // but only after the existing dirty confirmation is accepted.
    manager(cx);
    let create = cx.debug_bounds("manager-create-workflow").unwrap();
    cx.simulate_click(create.center(), Default::default());
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(s.settings.is_none() && s.test_panel.is_none() && !s.file_busy);
        assert!(!std::rc::Rc::ptr_eq(&prepared.0, &s.document_session));
        assert_eq!(draft.path(), None);
        assert!(draft.document().body().is_empty());
        assert!(draft.is_dirty() && !draft.editor().can_undo());
    });
}

#[gpui::test]
fn manager_create_keyboard_keeps_search_refusal_and_waits_for_save_as(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    let folder = tempfile::tempdir().unwrap();
    let saved_path = folder.path().join("previous-draft.lwflow");
    cx.simulate_keystrokes("a l o g enter x enter");
    let original = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty() && draft.editor().can_undo());
        (
            s.document_session.clone(),
            draft.document().clone(),
            draft.workflow_bytes(),
            draft.editor().history_state(),
        )
    });

    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("unmatched-5036");
    assert!(cx.debug_bounds("manager-no-matches").is_some());
    assert!(cx.debug_bounds("manager-create-workflow").is_none());
    cx.simulate_keystrokes("enter");
    cx.update(|w, c| {
        let state = studio.read(c).settings.as_ref().unwrap();
        assert_eq!(state.rows.len(), 1, "only the search field remains");
        assert!(state.controls.last().unwrap().is_focused(w));
    });
    assert!(!cx.has_pending_prompt());
    cx.simulate_keystrokes("escape");

    for complete in [false, true] {
        manager(cx);
        cx.simulate_keystrokes("shift-tab shift-tab");
        cx.update(|w, c| {
            let state = studio.read(c).settings.as_ref().unwrap();
            let index = state
                .rows
                .iter()
                .position(|row| matches!(row.intent, Intent::Example(Example::Blank)))
                .unwrap();
            assert!(state.controls[index].is_focused(w));
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| complete.then(|| saved_path.clone()));
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(!s.file_busy && s.test_panel.is_none());
            assert!(draft.is_dirty() && draft.path().is_none());
            if complete {
                assert!(!Rc::ptr_eq(&s.document_session, &original.0));
                assert!(draft.document().body().is_empty() && !draft.editor().can_undo());
            } else {
                assert!(Rc::ptr_eq(&s.document_session, &original.0));
                assert_eq!(draft.document(), &original.1);
                assert_eq!(draft.workflow_bytes(), original.2);
                assert_eq!(draft.editor().history_state(), original.3);
            }
        });
        assert_eq!(saved_path.is_file(), complete);
    }
    assert_eq!(fs::read(&saved_path).unwrap(), original.2);
    let opened = Document::open(saved_path).unwrap();
    assert_eq!(opened.editable().unwrap().document(), &original.1);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_browse_recent_dirty_cancel_preserves_exact_row_and_ignores_held_release(
    cx: &mut TestAppContext,
) {
    use std::rc::Rc;

    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
    cx.run_until_parked();

    // Test-only in-memory Recents: identical basenames and inert paths.
    // Both offers are cancelled before any Document::open can be called.
    let west = PathBuf::from("/__dot6_inert_recents__/west/order.lwflow");
    let east = PathBuf::from("/__dot6_inert_recents__/east/order.lwflow");
    for (locale, dark, width, height) in [
        (Locale::En, false, 900., 650.),
        (Locale::Vi, true, 352., 320.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            s.recent_workflows = vec![west.clone(), east.clone()];
            c.notify();
        });
        cx.run_until_parked();
        let (session, wire, history, selected, caller) = cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.path().is_none());
            let state = (
                s.document_session.clone(),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected_node().cloned(),
                s.file_trigger.clone(),
            );
            assert!(state.4.is_rendered(w));
            w.focus(&state.4, c);
            state
        });
        let original = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(draft.workflow_bytes(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert!(draft.is_dirty() && draft.editor().can_undo() && draft.path().is_none());
            assert_eq!(draft.selected_node(), selected.as_ref());
            assert_eq!(s.recent_workflows.as_slice(), &[west.clone(), east.clone()]);
            assert!(s.test_panel.is_none());
        };
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.resources");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let parent = studio.read_with(cx, |s, _| {
            s.settings
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .position(|row| row.intent == Intent::Manager)
                .unwrap()
        });
        cx.simulate_keystrokes(&vec!["tab"; parent].join(" "));
        cx.run_until_parked();
        let parent_handle = cx.update(|w, c| {
            let state = studio.read(c).settings.as_ref().unwrap();
            let row = &state.controls[parent];
            assert!(row.is_rendered(w) && row.is_focused(w));
            row.clone()
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let index = studio.read_with(cx, |s, _| {
            let manager = s.settings.as_ref().unwrap();
            assert!(manager.manager_view().unwrap().search.is_none());
            assert!(manager.back_target() == Some(Page::Resources));
            manager
                .rows
                .iter()
                .position(|row| matches!(&row.intent, Intent::Recent(path) if path == &east))
                .unwrap()
        });
        cx.simulate_keystrokes(&vec!["tab"; index].join(" "));
        cx.run_until_parked();
        let current_row = |cx: &mut VisualTestContext| {
            cx.update(|w, c| {
                let s = studio.read(c);
                original(s);
                let manager = s.settings.as_ref().unwrap();
                assert!(manager.manager_view().unwrap().search.is_none());
                assert!(manager.back_target() == Some(Page::Resources));
                assert!(manager.manager_view().unwrap().current(s));
                assert!(
                    matches!(&manager.rows[index].intent, Intent::Recent(path) if path == &east)
                );
                let row = &manager.controls[index];
                assert!(row.is_rendered(w) && row.is_focused(w));
                let mut rect = manager.scroll.bounds_for_item(index).unwrap();
                rect.origin += manager.scroll.offset();
                let visible = rect.intersect(&manager.scroll.bounds());
                assert!(visible.size.width > px(2.) && visible.size.height > px(2.));
                (row.clone(), visible)
            })
        };
        let (old, bounds) = current_row(cx);
        let point = bounds.center();
        cx.simulate_mouse_move(point, None, Modifiers::default());
        cx.simulate_mouse_down(point, gpui::MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.update(|w, c| {
            let s = studio.read(c);
            original(s);
            assert!(s.file_busy && s.settings.is_none() && !old.is_rendered(w));
        });
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        cx.run_until_parked();
        let (first, exposed) = current_row(cx);
        assert!(first != old && exposed.contains(&point));
        cx.simulate_mouse_up(point, gpui::MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            original(s);
            assert!(!s.file_busy && !s.error && first.is_focused(w));
        });

        // The same rendered row still works on a fresh deliberate press.
        cx.simulate_click(point, Default::default());
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        cx.run_until_parked();
        let (second, _) = current_row(cx);
        assert!(second != first);
        let back = cx.debug_bounds("workspace-back").unwrap();
        cx.simulate_click(back.center(), Default::default());
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            original(s);
            let resources = s.settings.as_ref().unwrap();
            let row = &resources.controls[parent];
            assert!(
                resources.back_target().is_none()
                    && resources.rows[parent].intent == Intent::Manager
            );
            assert!(row != &parent_handle && row.is_rendered(w) && row.is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            original(s);
            assert!(s.settings.is_none() && caller.is_focused(w) && !s.file_busy);
        });
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_current_distinguishes_same_authored_label_by_stable_id(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    let mut previous_hit = None;
    for (locale, dark, width, height, id, other) in [
        (Locale::En, false, 960., 660., "onlyalpha", "onlybeta"),
        (Locale::Vi, true, 352., 320., "onlybeta", "onlyalpha"),
    ] {
        let wire = serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "workflow_id": id,
            "name": "Đơn hàng North",
            "revision": 7,
            "variables": [],
            "resources": [],
            "subflows": [],
            "body": [],
            "layout": {"positions": {}}
        }))
        .unwrap();
        let OpenedWorkflow::Editable(workflow) = decode(&wire).unwrap() else {
            panic!("canonical editable in-memory fixture");
        };
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::from_template(workflow))),
                "Current workflow",
                w,
                c,
            );
            s.locale = locale;
            s.apply_theme(dark, c);
            c.notify();
        });
        cx.run_until_parked();
        let (caller, session, wire, history, selected) = cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert_eq!(s.document.title(), "Đơn hàng North");
            assert_eq!(draft.document().id().as_str(), id);
            assert!(draft.path().is_none() && draft.is_dirty());
            let caller = s.file_trigger.clone();
            assert!(caller.is_rendered(w));
            let snapshot = (
                caller.clone(),
                s.document_session.clone(),
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected_node().cloned(),
            );
            w.focus(&caller, c);
            snapshot
        });
        let unchanged = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(draft.document().id().as_str(), id);
            assert_eq!(draft.workflow_bytes(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert!(draft.selected_node() == selected.as_ref());
            assert!(draft.is_dirty() && draft.path().is_none());
            assert!(s.recent_workflows.is_empty() && !s.file_busy && s.test_panel.is_none());
        };

        manager(cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("manager-active-workflow-id").is_none());
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        cx.simulate_input(other);
        cx.run_until_parked();
        assert!(cx.debug_bounds("manager-no-matches").is_some());
        assert!(cx.debug_bounds("manager-active-workflow-id").is_none());

        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(id);
        cx.run_until_parked();
        let hit = cx.update(|w, c| {
            let s = studio.read(c);
            unchanged(s);
            let state = s.settings.as_ref().unwrap();
            assert!(state.controls[0].is_focused(w));
            assert_eq!(state.rows.len(), 2);
            let row = &state.rows[1];
            assert!(row.intent == Intent::Close);
            assert_eq!(row.label, "Đơn hàng North");
            let identity = row.find_identity.as_ref().unwrap();
            assert_eq!(identity.id, id);
            assert!(identity.authored_name.is_none());
            assert!(state.controls[1].is_rendered(w));
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let stable_id = format!("{}: {id}", locale.label(WORKFLOW_ID));
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"].as_str().is_some_and(|label| {
                        label.starts_with("Đơn hàng North") && label.contains(&stable_id)
                    })
            }));
            state.controls[1].clone()
        });
        assert!(cx.debug_bounds("manager-active-workflow-id").is_some());
        assert!(cx.debug_bounds("manager-active-authored-name").is_none());
        if let Some(retired) = previous_hit.replace(hit.clone()) {
            assert!(retired != hit);
            studio.update_in(cx, |s, w, c| {
                s.choose_workspace_control(1, &retired, Some(&Intent::Close), w, c);
                unchanged(s);
                assert!(s.settings.as_ref().unwrap().controls[0].is_focused(w));
            });
        }

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            unchanged(studio.read(c));
            assert!(hit.is_focused(w));
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            unchanged(s);
            assert!(s.settings.is_none() && caller.is_focused(w));
        });
        assert!(!cx.has_pending_prompt());
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_failed_recent_keeps_exact_painted_path_and_requires_explicit_retry(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let available = root.join("recover.lwflow");
    let missing = root.join("missing").join("recover.lwflow");
    let original_file = Example::Review.draft().unwrap().to_bytes().unwrap();
    fs::write(&available, &original_file).unwrap();
    assert!(!missing.exists());

    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        s.recent_workflows = vec![available.clone(), missing.clone()];
        c.notify();
    });
    cx.run_until_parked();
    let original = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty() && draft.path().is_none());
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected.clone(),
            s.recent_workflows.clone(),
        )
    };
    let (before, session) = studio.read_with(cx, |s, _| (original(s), s.document_session.clone()));
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("recover.lwflow");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter down");
    cx.run_until_parked();

    let current = |cx: &mut VisualTestContext, failed: bool| {
        cx.update(|w, c| {
            let s = studio.read(c);
            let manager = s.settings.as_ref().unwrap();
            let view = manager.manager_view().unwrap();
            let search = view.search.as_ref().unwrap();
            assert!(view.current(s));
            assert_eq!(search.query, "recover.lwflow");
            assert_eq!(search.input.read(c).value(), "recover.lwflow");
            assert_eq!(manager.rows.len(), 3);
            assert!(manager.rows[1].intent == Intent::Recent(available.clone()));
            assert!(manager.rows[2].intent == Intent::Recent(missing.clone()));
            assert!(manager.controls[2].is_rendered(w) && manager.controls[2].is_focused(w));
            assert_eq!(
                view.failed_recent.as_deref(),
                failed.then_some(missing.as_path())
            );
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(original(s), before);
            assert!(!s.file_busy && s.open_file_request.is_none());
            (search.input.clone(), manager.controls[2].clone())
        })
    };
    let (input, original_paint) = current(cx, false);

    // An ordinary Cancel takes the same route in filtered Find and does no read.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(Locale::Vi.label(Msg::Cancel));
    cx.run_until_parked();
    let (same_input, cancelled_paint) = current(cx, false);
    assert!(same_input == input && cancelled_paint != original_paint);
    assert!(cx.debug_bounds("manager-recent-open-error").is_none());

    // Both rows have the same label. Only the selected exact missing path is tried.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
    cx.run_until_parked();
    let (same_input, failed_paint) = current(cx, true);
    assert!(same_input == input && failed_paint != cancelled_paint);
    assert!(cx.debug_bounds("manager-recent-open-error").is_some());
    assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_paths());

    // A retired painted row cannot open or retry even when index and path agree.
    studio.update_in(cx, |s, w, c| {
        s.choose_workspace_control(
            2,
            &cancelled_paint,
            Some(&Intent::Recent(missing.clone())),
            w,
            c,
        );
    });
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(current(cx, true).1 == failed_paint);

    // A deliberate new selection of the existing other row uses the usual prompt.
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let opened = s.document.editable().unwrap();
        assert!(s.settings.is_none() && !s.error && !s.file_busy);
        assert!(!Rc::ptr_eq(&s.document_session, &session));
        assert_eq!(opened.path(), Some(available.as_path()));
        assert!(!opened.is_dirty());
        assert_eq!(s.recent_workflows, [available.clone(), missing.clone()]);
    });
    assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
    assert!(!missing.exists());
    assert_eq!(fs::read(&available).unwrap(), original_file);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_failed_recent_opens_only_an_explicit_alternate_chooser(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let peer = root.join("recover.lwflow");
    let missing = root.join("missing").join("recover.lwflow");
    let selected = root.join("alternative.lwflow");
    let bytes = Example::Review.draft().unwrap().to_bytes().unwrap();
    fs::write(&peer, &bytes).unwrap();
    fs::write(&selected, &bytes).unwrap();
    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.file_trigger, c);
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        s.recent_workflows = vec![peer.clone(), missing.clone()];
        c.notify();
    });
    cx.run_until_parked();
    let state = |s: &Studio| {
        let d = s.document.editable().unwrap();
        assert!(d.path().is_none() && d.is_dirty());
        (
            d.workflow_bytes(),
            d.editor().history_state(),
            d.selected.clone(),
            s.recent_workflows.clone(),
        )
    };
    let (original, session) = studio.read_with(cx, |s, _| (state(s), s.document_session.clone()));
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("recover.lwflow");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter down ctrl-shift-o");
    cx.run_until_parked();
    assert!(cx.debug_bounds("manager-find-open").is_none() && !cx.did_prompt_for_paths());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
    cx.run_until_parked();
    let retained = |cx: &mut VisualTestContext| {
        cx.update(|w, c| {
            let s = studio.read(c);
            let held = s.settings.as_ref().unwrap();
            let view = held.manager_view().unwrap();
            let search = view.search.as_ref().unwrap();
            let (open, failed) = held.manager_find_open_origin(s, c).unwrap();
            assert_eq!(failed, Some(missing.as_path()));
            assert_eq!(search.input.read(c).value(), "recover.lwflow");
            assert!(held.rows[1].intent == Intent::Recent(peer.clone()));
            assert!(held.rows[2].intent == Intent::Recent(missing.clone()));
            assert!(held.controls[2].is_rendered(w) && held.controls[2].is_focused(w));
            assert!(open.is_rendered(w));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(state(s), original);
            (search.input.clone(), held.controls[2].clone(), open.clone())
        })
    };
    let (input, row, open) = retained(cx);
    assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_paths());
    let button = cx.debug_bounds("manager-find-open").unwrap();
    assert!(
        cx.debug_bounds("workspace-dialog")
            .unwrap()
            .contains(&button.center())
    );
    cx.simulate_click(button.center(), Default::default());
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    let (same_input, fresh_row, fresh_open) = retained(cx);
    assert!(same_input == input && fresh_row != row && fresh_open != open);
    studio.update_in(cx, |s, w, c| s.open_manager_find_file(&open, w, c));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    assert!(retained(cx).2 == fresh_open);

    for (answer, cancelled) in [(Msg::Cancel, true), (Msg::Discard, false)] {
        cx.simulate_keystrokes("ctrl-shift-o");
        cx.run_until_parked();
        assert!(cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        cx.simulate_path_prompt_response(|_| Some(vec![selected.clone()]));
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(Locale::Vi.label(answer));
        cx.run_until_parked();
        if cancelled {
            let (same_input, after_cancel, new_open) = retained(cx);
            assert!(same_input == input && after_cancel != fresh_row && new_open != fresh_open);
        }
    }
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.path(), Some(selected.as_path()));
        assert!(!d.is_dirty() && s.settings.is_none() && !s.file_busy);
        assert!(!Rc::ptr_eq(&s.document_session, &session));
        assert_eq!(
            s.recent_workflows,
            [selected.clone(), peer.clone(), missing.clone()]
        );
    });
    assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
    assert!(!missing.exists());
    assert_eq!(fs::read(&peer).unwrap(), bytes);
    assert_eq!(fs::read(&selected).unwrap(), bytes);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_alternate_open_keeps_failed_row_when_nested_save_as_does_not_commit(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let peer = root.join("recover.lwflow");
    let missing = root.join("missing").join("recover.lwflow");
    let target = root.join("replacement.lwflow");
    let occupied = root.join("occupied.lwflow");
    let bytes = Example::Review.draft().unwrap().to_bytes().unwrap();
    let occupied_bytes = Example::OrderCode.draft().unwrap().to_bytes().unwrap();
    fs::write(&peer, &bytes).unwrap();
    fs::write(&target, &bytes).unwrap();
    fs::write(&occupied, &occupied_bytes).unwrap();

    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.file_trigger, c);
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        s.recent_workflows = vec![peer.clone(), missing.clone()];
        c.notify();
    });
    cx.run_until_parked();
    let state = |s: &Studio| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty() && d.path().is_none());
        (
            d.workflow_bytes(),
            d.editor().history_state(),
            d.selected.clone(),
            s.recent_workflows.clone(),
        )
    };
    let (original, session) = studio.read_with(cx, |s, _| (state(s), s.document_session.clone()));
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("recover.lwflow");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter down enter");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt() && !cx.did_prompt_for_paths());
    cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
    cx.run_until_parked();

    let current = |cx: &mut VisualTestContext, collision: bool| {
        cx.update(|w, c| {
            let s = studio.read(c);
            let held = s.settings.as_ref().expect(
                "nested Save As without a commit must restore the original failed Find row",
            );
            let view = held.manager_view().unwrap();
            let search = view.search.as_ref().unwrap();
            let (open, failed) = held.manager_find_open_origin(s, c).unwrap();
            assert_eq!(failed, Some(missing.as_path()));
            assert_eq!(search.query, "recover.lwflow");
            assert_eq!(search.input.read(c).value(), "recover.lwflow");
            assert!(held.rows[1].intent == Intent::Recent(peer.clone()));
            assert!(held.rows[2].intent == Intent::Recent(missing.clone()));
            assert!(held.controls[2].is_rendered(w) && held.controls[2].is_focused(w));
            assert!(open.is_rendered(w) && view.save_as_occupied == collision);
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(state(s), original);
            assert!(!s.file_busy && s.open_file_request.is_none());
            if collision {
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Alert"
                        && node["aria"]["label"] == Locale::Vi.label(Msg::SaveExists)
                }));
            }
            (search.input.clone(), held.controls[2].clone(), open.clone())
        })
    };
    let select_target = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-shift-o");
        cx.run_until_parked();
        assert!(cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        cx.simulate_path_prompt_response(|_| Some(vec![target.clone()]));
        cx.run_until_parked();
        assert!(cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
    };
    let (input, mut row, mut open) = current(cx, false);
    for collision in [false, true] {
        select_target(cx);
        cx.simulate_prompt_answer("Lưu");
        cx.run_until_parked();
        assert!(cx.did_prompt_for_new_path() && !cx.has_pending_prompt());
        cx.simulate_new_path_selection(|_| collision.then(|| occupied.clone()));
        cx.run_until_parked();
        let (same_input, fresh_row, fresh_open) = current(cx, collision);
        assert!(input == same_input && row != fresh_row && open != fresh_open);
        assert_eq!(
            cx.debug_bounds("manager-recent-save-as-error").is_some(),
            collision
        );
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(fs::read(&occupied).unwrap(), occupied_bytes);
        studio.update_in(cx, |s, w, c| s.open_manager_find_file(&open, w, c));
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_paths());
        row = fresh_row;
        open = fresh_open;
    }

    select_target(cx);
    cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let opened = s.document.editable().unwrap();
        assert_eq!(opened.path(), Some(target.as_path()));
        assert!(!opened.is_dirty() && !opened.editor().can_undo());
        assert!(!Rc::ptr_eq(&s.document_session, &session));
        assert!(s.settings.is_none() && !s.file_busy && s.open_file_request.is_none());
        assert_eq!(
            s.recent_workflows,
            [target.clone(), peer.clone(), missing.clone()]
        );
    });
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
    assert!(!missing.exists());
    assert_eq!(fs::read(&peer).unwrap(), bytes);
    assert_eq!(fs::read(&target).unwrap(), bytes);
    assert_eq!(fs::read(&occupied).unwrap(), occupied_bytes);
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn manager_find_in_place_save_journey(cx: &mut TestAppContext, drift: bool) {
    use lensweft_editor::{
        Action, EditorSession, Id, Node, WorkflowDocument, workflow::WorkflowDraft,
    };

    let fixture = tempfile::tempdir().unwrap();
    let path = fixture
        .path()
        .canonicalize()
        .unwrap()
        .join("already-saved.lwflow");
    let (studio, cx) = workspace(cx);
    let doc = WorkflowDocument::new(
        Id::new("find-save-current").unwrap(),
        0,
        vec![Node::Action {
            id: Id::new("find-save-first").unwrap(),
            action: Action::Log {
                message: "First synthetic step".into(),
            },
        }],
    )
    .unwrap();
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::from_template(WorkflowDraft::new(
                "Đơn hàng North",
                EditorSession::new(doc),
            )))),
            "Fixture",
            w,
            c,
        );
    });
    cx.simulate_accessibility_activation();
    let query = "find-save-current";
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.run_until_parked();
    cx.simulate_input(query);
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("manager-find-save").is_none(),
        "pathless is not an in-place Save"
    );
    cx.simulate_keystrokes("escape ctrl-s");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    let prior = fs::read(&path).unwrap();
    cx.simulate_keystrokes("a l o g enter y enter");
    cx.run_until_parked();
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        w.focus(&s.file_trigger, c);
        c.notify();
    });
    cx.run_until_parked();

    let snapshot = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.path(), Some(path.as_path()));
        assert_eq!(s.recent_workflows.as_slice(), std::slice::from_ref(&path));
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected.clone(),
        )
    };
    let (before, session) = studio.read_with(cx, |s, _| {
        assert!(s.document.editable().unwrap().is_dirty());
        (snapshot(s), s.document_session.clone())
    });
    assert_ne!(prior, before.0);

    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("help.resources");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let parent = studio.read_with(cx, |s, _| {
        s.settings
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|row| row.intent == Intent::Manager)
            .unwrap()
    });
    cx.simulate_keystrokes(&vec!["tab"; parent].join(" "));
    cx.simulate_keystrokes("enter ctrl-f");
    cx.run_until_parked();
    cx.simulate_input("does-not-match");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("manager-find-save").is_none(),
        "no exact active hit"
    );
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(query);
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let (input, old_row, old_save) = cx.update(|w, c| {
        let s = studio.read(c);
        let settings = s.settings.as_ref().unwrap();
        assert!(settings.back_target() == Some(Page::Resources));
        let (save, row) = settings.manager_find_save_origin(s, c).unwrap();
        assert!(save.is_rendered(w) && settings.controls[row].is_focused(w));
        let search = settings.manager_view().unwrap().search.as_ref().unwrap();
        (
            search.input.clone(),
            settings.controls[row].clone(),
            save.clone(),
        )
    });

    let other = Example::OrderCode.draft().unwrap().to_bytes().unwrap();
    if drift {
        fs::write(&path, &other).unwrap();
        let button = cx.debug_bounds("manager-find-save").unwrap();
        cx.simulate_click(button.center(), Default::default());
    } else {
        cx.simulate_keystrokes("alt-s");
    }
    cx.run_until_parked();
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(Rc::ptr_eq(&s.document_session, &session));
        assert_eq!(snapshot(s), before);
        assert_eq!(s.document.editable().unwrap().is_dirty(), drift);
        let settings = s.settings.as_ref().unwrap();
        let view = settings.manager_view().unwrap();
        assert!(view.current(s) && settings.back_target() == Some(Page::Resources));
        let search = view.search.as_ref().unwrap();
        assert!(search.input == input);
        assert_eq!(search.query, query);
        assert_eq!(search.input.read(c).value(), query);
        assert!(settings.rows[1].intent == Intent::Close);
        assert!(settings.controls[1].is_rendered(w) && settings.controls[1].is_focused(w));
        if drift {
            assert!(settings.controls[1] == old_row && old_save.is_rendered(w));
            assert_eq!(
                view.find_save_error.as_deref(),
                Some(Locale::Vi.label(Msg::SaveExternalChange))
            );
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Alert"
                    && node["aria"]["label"] == Locale::Vi.label(Msg::SaveExternalChange)
            }));
        } else {
            assert!(settings.controls[1] != old_row && !old_save.is_rendered(w));
            assert!(view.find_save_error.is_none());
        }
    });
    assert!(cx.debug_bounds("manager-find-recovery-copy").is_none());
    if drift {
        assert_eq!(fs::read(&path).unwrap(), other);
    } else {
        assert_eq!(fs::read(&path).unwrap(), before.0);
        assert!(cx.debug_bounds("manager-find-save").is_none());
        studio.update_in(cx, |s, w, c| s.save_manager_find_existing(&old_save, w, c));
        cx.run_until_parked();
        assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
        assert_eq!(fs::read(&path).unwrap(), before.0);
    }
    let back = cx.debug_bounds("workspace-back").unwrap();
    cx.simulate_click(back.center(), Default::default());
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let settings = s.settings.as_ref().unwrap();
        assert!(
            settings.rows[parent].intent == Intent::Manager
                && settings.controls[parent].is_focused(w)
        );
        assert_eq!(snapshot(s), before);
    });
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_save_updates_only_exact_existing_path_and_retains_find(cx: &mut TestAppContext) {
    manager_find_in_place_save_journey(cx, false);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_save_refuses_external_change_without_retiring_live_find(cx: &mut TestAppContext) {
    manager_find_in_place_save_journey(cx, true);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_pathless_save_as_retains_visit_then_reopens_exact_recent(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let occupied = dir.path().join("occupied.lwflow");
    let new_file = dir.path().join("saved-starter.lwflow");
    let stale = dir.path().join("retired-visit.lwflow");
    let old_destination = b"existing destination must not change";
    fs::write(&occupied, old_destination).unwrap();
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        c.notify();
    });
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.run_until_parked();

    // The canonical Templates shelf on this base does not have the donor's
    // private Split filter. Choose the incumbent starter by its exact row.
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("workspace.templates");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let template_row = studio.read_with(cx, |s, _| {
        s.settings
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|row| row.intent == Intent::Example(Example::OrderCode))
            .unwrap()
    });
    for _ in 0..template_row {
        cx.simulate_keystrokes("tab");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    if cx.has_pending_prompt() {
        cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
        cx.run_until_parked();
    }
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(
            draft.document(),
            Example::OrderCode.draft().unwrap().editor().document()
        );
        assert!(draft.path().is_none() && s.settings.is_none());
    });
    cx.simulate_keystrokes("a l o g enter z enter");
    cx.run_until_parked();
    let snapshot = |s: &Studio| {
        let d = s.document.editable().unwrap();
        (
            d.workflow_bytes(),
            d.editor().history_state(),
            d.selected.clone(),
        )
    };
    let (query, session, before) = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.editor().can_undo() && d.is_dirty());
        (
            d.document().id().as_str().to_owned(),
            s.document_session.clone(),
            snapshot(s),
        )
    });

    let enter_find = |cx: &mut VisualTestContext| {
        manager(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("not-a-matching-starter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("manager-find-save-as").is_none());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(&query);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("manager-find-save-as").is_some());
        assert!(cx.debug_bounds("manager-find-save").is_none());
    };
    let verify_dirty = |cx: &mut VisualTestContext, occupied: bool| {
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let view = state.manager_view().unwrap();
            let search = view.search.as_ref().unwrap();
            let (paint, row) = state
                .manager_find_save_route(s, FindSave::ChoosePath, c)
                .unwrap();
            assert!(paint.is_rendered(w) && state.controls[row].is_focused(w));
            assert_eq!(search.query, query);
            assert_eq!(search.input.read(c).value(), query);
            assert!(!view.find_save_as_uncertain);
            let expected = occupied.then(|| Locale::Vi.label(Msg::SaveExists));
            assert_eq!(view.find_save_error.as_deref(), expected);
            let draft = s.document.editable().unwrap();
            assert!(draft.path().is_none() && draft.is_dirty() && s.recent_workflows.is_empty());
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
            (search.input.clone(), paint.clone())
        })
    };

    enter_find(cx);
    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path() && !cx.has_pending_prompt());
    // The native chooser is still outstanding when the existing close action
    // retires Find; returning its selection must not write on the old pin.
    studio.update_in(cx, |s, w, c| s.close_settings(false, w, c));
    cx.simulate_new_path_selection(|_| Some(stale.clone()));
    cx.run_until_parked();
    assert!(!stale.exists());
    studio.read_with(cx, |s, _| {
        assert!(s.settings.is_none() && !s.file_busy && s.document.path().is_none());
        assert!(Rc::ptr_eq(&s.document_session, &session));
        assert_eq!(snapshot(s), before);
    });

    enter_find(cx);
    let (input, first) = verify_dirty(cx, false);
    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path() && !cx.has_pending_prompt());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    let (same, second) = verify_dirty(cx, false);
    assert!(same == input && second != first);

    let button = cx.debug_bounds("manager-find-save-as").unwrap().center();
    cx.simulate_click(button, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(occupied.clone()));
    cx.run_until_parked();
    let (same, third) = verify_dirty(cx, true);
    assert!(same == input && third != second);
    assert!(cx.debug_bounds("manager-save-error").is_some());
    assert_eq!(fs::read(&occupied).unwrap(), old_destination);
    studio.update_in(cx, |s, w, c| s.save_manager_find_as(&second, w, c));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path());

    cx.simulate_keystrokes("alt-s");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(new_file.clone()));
    cx.run_until_parked();
    let saved = new_file.canonicalize().unwrap();
    assert_eq!(fs::read(&saved).unwrap(), before.0);
    assert_eq!(fs::read(&occupied).unwrap(), old_destination);
    cx.update(|w, c| {
        let s = studio.read(c);
        let state = s.settings.as_ref().unwrap();
        let view = state.manager_view().unwrap();
        let search = view.search.as_ref().unwrap();
        assert!(view.current(s) && search.input == input && state.controls[1].is_focused(w));
        assert_eq!(search.query, query);
        assert_eq!(search.input.read(c).value(), query);
        assert_eq!(snapshot(s), before);
        assert_eq!(s.document.path(), Some(saved.as_path()));
        assert!(
            !s.document.editable().unwrap().is_dirty() && Rc::ptr_eq(&s.document_session, &session)
        );
    });
    assert!(cx.debug_bounds("manager-find-save-as").is_none());
    assert!(cx.debug_bounds("manager-find-save").is_none());
    assert!(cx.debug_bounds("manager-save-error").is_none());

    cx.simulate_keystrokes("escape ctrl-k");
    cx.simulate_input("workspace.templates");
    cx.simulate_keystrokes("enter enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert!(s.document.editable().unwrap().document().body().is_empty());
        assert!(!Rc::ptr_eq(&s.document_session, &session));
    });
    manager(cx);
    let recent = studio.read_with(cx, |s, _| {
        s.settings
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|row| matches!(&row.intent, Intent::Recent(path) if path == &saved))
            .unwrap()
    });
    for _ in 0..recent {
        cx.simulate_keystrokes("tab");
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    if cx.has_pending_prompt() {
        cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
        cx.run_until_parked();
    }
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(!s.file_busy && s.settings.is_none());
        assert_eq!(d.path(), Some(saved.as_path()));
        assert_eq!(d.workflow_bytes(), before.0);
        assert!(!d.is_dirty() && !d.editor().can_undo());
        assert!(!Rc::ptr_eq(&s.document_session, &session));
        assert_eq!(s.recent_workflows.as_slice(), std::slice::from_ref(&saved));
    });
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

#[test]
fn recent_folder_captions_use_the_full_unchanged_manager_snapshot() {
    let shared = PathBuf::from("workspace");
    let north_folder = shared.join("North").join("Archive");
    let south_folder = shared.join("South").join("Archive");
    let north = north_folder.join("shared-name.lwflow");
    let south = south_folder.join("shared-name.lwflow");
    let unmatched = north_folder.join("another-name.lwflow");
    let pinned = vec![north.clone(), south.clone(), unmatched.clone()];
    let manager = ManagerView {
        history_warning: None,
        session: Rc::new(()),
        draft: None,
        current: None,
        recent: pinned.clone(),
        search: None,
        parked_find: None,
        failed_recent: None,
        explicit_open_error: None,
        find_open: None,
        save_as_occupied: false,
        find_save: None,
        find_save_error: None,
        find_save_as_uncertain: false,
    };

    assert_eq!(
        duplicate_recent_folder(&north, &manager.recent).as_deref(),
        Some("North / Archive")
    );
    assert_eq!(
        duplicate_recent_folder(&south, &manager.recent).as_deref(),
        Some("South / Archive")
    );
    // A caller deriving labels from visible rows would lose the distinction.
    assert_eq!(
        duplicate_recent_folder(&south, std::slice::from_ref(&south)),
        None
    );
    assert_eq!(duplicate_recent_folder(&unmatched, &manager.recent), None);
    assert_eq!(manager.recent, pinned);

    let same_parent = north_folder.join("SHARED-NAME.LWFLOW");
    let alternatives = [north.clone(), same_parent.clone()];
    let full_parent = north_folder.display().to_string();
    assert_ne!(north, same_parent);
    for path in &alternatives {
        // Same folded basename and identical ancestor components: no unique suffix.
        assert_eq!(
            duplicate_recent_folder(path, &alternatives).as_deref(),
            Some(full_parent.as_str())
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn templates_resources_round_trip_returns_to_its_exact_fresh_opener(cx: &mut TestAppContext) {
    for (locale, dark, width, height) in [
        (Locale::En, false, 960., 660.),
        (Locale::Vi, true, 352., 320.),
    ] {
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("a l o g enter x enter");
        cx.simulate_resize(size(px(width), px(height)));
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            c.notify();
        });
        cx.run_until_parked();
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.editor().can_undo() && draft.path().is_none());
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        let unchanged = |s: &Studio| {
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
            assert!(s.test_panel.is_none() && !s.file_busy);
        };

        manager(cx);
        let templates = studio.read_with(cx, |s, _| {
            s.settings
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .position(|row| row.intent == Intent::Templates)
                .unwrap()
        });
        for _ in 0..templates {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let (resources, trace) = studio.read_with(cx, |s, _| {
            unchanged(s);
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Manager));
            assert!(shelf.rows[0].intent == Intent::Example(Example::Blank));
            for (index, example) in Example::ALL.iter().copied().enumerate() {
                assert!(shelf.rows[index + 1].intent == Intent::Example(example));
            }
            assert!(shelf.rows[Example::ALL.len() + 1].intent == Intent::Manager);
            let resources = shelf
                .rows
                .iter()
                .position(|row| row.intent == Intent::Resources)
                .expect("Templates must expose the existing Resources journey");
            let trace = shelf
                .rows
                .iter()
                .position(|row| row.intent == Intent::Example(Example::Trace))
                .unwrap();
            (resources, trace)
        });
        for _ in 0..resources {
            cx.simulate_keystrokes("tab");
        }
        cx.run_until_parked();
        let old = cx.update(|w, c| {
            let s = studio.read(c);
            let shelf = s.settings.as_ref().unwrap();
            let row = &shelf.controls[resources];
            assert!(row.is_focused(w) && row.is_rendered(w));
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = format!(
                "{} · {}",
                locale.label(Msg::Resources),
                locale.label(Msg::StartHelpHint)
            );
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button" && node["aria"]["label"] == label
            }));
            row.clone()
        });
        assert!(!cx.has_pending_prompt());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let template_return = studio.read_with(cx, |s, _| {
            unchanged(s);
            let child = s.settings.as_ref().unwrap();
            assert!(child.back_target() == Some(Page::Templates));
            assert!(child.rows.iter().any(|row| row.intent == Intent::Commands));
            child
                .rows
                .iter()
                .position(|row| row.intent == Intent::Templates)
                .unwrap()
        });
        assert!(!cx.has_pending_prompt());
        if locale == Locale::Vi {
            let back = cx.debug_bounds("workspace-back").unwrap();
            cx.simulate_click(back.center(), Default::default());
        } else {
            for _ in 0..template_return {
                cx.simulate_keystrokes("tab");
            }
            cx.simulate_keystrokes("enter");
        }
        cx.run_until_parked();
        let fresh = cx.update(|w, c| {
            let s = studio.read(c);
            unchanged(s);
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Manager));
            assert!(shelf.rows[resources].intent == Intent::Resources);
            let row = &shelf.controls[resources];
            assert!(*row != old && row.is_rendered(w) && row.is_focused(w));
            let mut bounds = shelf.scroll.bounds_for_item(resources).unwrap();
            bounds.origin += shelf.scroll.offset();
            let visible = bounds.intersect(&shelf.scroll.bounds());
            assert!(visible.size.width > px(0.) && visible.size.height > px(0.));
            row.clone()
        });
        studio.update_in(cx, |s, w, c| {
            s.choose_workspace_control(resources, &old, Some(&Intent::Resources), w, c);
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Manager));
            assert!(shelf.controls[resources] == fresh && fresh.is_focused(w));
            unchanged(s);
        });

        // Existing authoring stays explicit and uses its ordinary dirty guard.
        for _ in trace..resources {
            cx.simulate_keystrokes("shift-tab");
        }
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.rows[trace].intent == Intent::Example(Example::Trace));
            assert!(shelf.controls[trace].is_focused(w));
            unchanged(s);
        });
        assert!(!cx.has_pending_prompt());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        cx.run_until_parked();
        studio.read_with(cx, |s, _| unchanged(s));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn unfiltered_templates_disclose_real_starter_structure_and_directions_without_editing(
    cx: &mut TestAppContext,
) {
    for (locale, dark, width, height) in [
        (Locale::En, false, 960., 660.),
        (Locale::Vi, true, 352., 320.),
    ] {
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("a l o g enter x enter");
        cx.simulate_resize(size(px(width), px(height)));
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            c.notify();
        });
        cx.run_until_parked();
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.editor().can_undo() && draft.path().is_none());
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        manager(cx);
        let templates = studio.read_with(cx, |s, _| {
            s.settings
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .position(|row| row.intent == Intent::Templates)
                .unwrap()
        });
        for _ in 0..templates {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let trace = studio.read_with(cx, |s, _| {
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Manager));
            assert!(shelf.rows[0].intent == Intent::Example(Example::Blank));
            assert!(shelf.rows.iter().any(|row| row.intent == Intent::Resources));
            shelf
                .rows
                .iter()
                .position(|row| row.intent == Intent::Example(Example::Trace))
                .unwrap()
        });
        for _ in 0..trace {
            cx.simulate_keystrokes("tab");
        }
        cx.run_until_parked();
        let focus = cx.update(|w, c| {
            let row = &studio.read(c).settings.as_ref().unwrap().controls[trace];
            assert!(row.is_rendered(w) && row.is_focused(w));
            row.clone()
        });
        // The fixture retains Blank, Review, Order code, and Trace in that order.
        // TestApp's debug selector lookup takes a static selector name.
        assert_eq!(trace, 3);
        let structure = "template-structure-3";
        let interface = "template-interface-3";
        assert!(cx.debug_bounds(structure).is_none() && cx.debug_bounds(interface).is_none());
        let disclosure = cx
            .debug_bounds("templates-details")
            .expect("the unfiltered Templates shelf must expose the real Starter Details");
        assert!(disclosure.size.width > px(0.));
        assert!(!cx.has_pending_prompt());
        if locale == Locale::Vi {
            cx.simulate_click(disclosure.center(), Default::default());
        } else {
            cx.simulate_keystrokes("ctrl-i");
        }
        cx.run_until_parked();
        assert!(cx.debug_bounds(structure).is_some() && cx.debug_bounds(interface).is_some());
        let checked_focus_and_draft = |s: &Studio, w: &Window| {
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Manager));
            assert!(shelf.rows[trace].intent == Intent::Example(Example::Trace));
            assert!(shelf.controls[trace] == focus && focus.is_rendered(w) && focus.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
            assert!(!s.file_busy && s.test_panel.is_none());
        };
        cx.update(|w, c| {
            checked_focus_and_draft(studio.read(c), w);
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let (steps, input, local, output) = if locale == Locale::Vi {
                (
                    "Bước cấp cao nhất",
                    "Đầu vào",
                    "Mục dữ liệu cục bộ",
                    "Đầu ra",
                )
            } else {
                ("Top-level steps", "Input", "Local", "Output")
            };
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"].as_str().is_some_and(|label| {
                        label.contains(&format!("{steps}: 2"))
                            && label.contains(&format!("{input}: Result (src) · Text"))
                            && label.contains(&format!("{local}: Result (local) · Text"))
                            && label.contains(&format!("{output}: Result (dest) · Text"))
                    })
            }));
        });
        assert!(!cx.has_pending_prompt());
        cx.simulate_keystrokes("ctrl-i");
        cx.run_until_parked();
        assert!(cx.debug_bounds(structure).is_none() && cx.debug_bounds(interface).is_none());
        cx.update(|w, c| checked_focus_and_draft(studio.read(c), w));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_explicit_designer_return_focuses_current_step_without_replacing_the_draft(
    cx: &mut TestAppContext,
) {
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
                w.simulate_next_frame(app);
            });
        }
    };
    for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1100.), px(780.))
        });
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        // Use the stock Add Log authoring route to obtain a dirty, selected,
        // pathless draft, without invoking any Save/Open or writing a fixture.
        cx.simulate_keystrokes("a l o g enter x enter");
        cx.simulate_accessibility_activation();
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected_node().map(|node| node.id().clone()),
                draft.is_dirty(),
                draft.path().map(PathBuf::from),
                s.recent_workflows.clone(),
            )
        };
        let (session, before, origin) = cx.update(|w, app| {
            let s = studio.read(app);
            let token = s.file_trigger.clone();
            let proof = (s.document_session.clone(), snapshot(s), token.clone());
            assert!(token.is_rendered(w));
            w.focus(&token, app);
            proof
        });
        assert!(before.3 && before.2.is_some() && before.4.is_none());

        // The established active row/Close behavior is not repurposed.
        manager(cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.settings.is_none() && origin.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
        });

        manager(cx);
        cx.run_until_parked();
        let action = cx
            .debug_bounds("manager-return-to-designer")
            .expect("Manager must offer an explicit Return to Designer without reopening the current workflow");
        let shell = cx.debug_bounds("workspace-dialog").unwrap();
        assert!(
            action.left() >= shell.left()
                && action.right() <= shell.right()
                && action.top() >= shell.top()
                && action.bottom() <= shell.bottom()
        );
        cx.update(|w, app| {
            let s = studio.read(app);
            let state = s.settings.as_ref().unwrap();
            assert!(state.rows[0].intent == Intent::Close && state.controls[0].is_focused(w));
            let a11y: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = if locale == Locale::En {
                "Return to Designer"
            } else {
                "Về trình thiết kế"
            };
            assert!(a11y["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button" && node["aria"]["label"] == label
            }));
        });
        if compact {
            cx.simulate_click(action.center(), Modifiers::default());
        } else {
            let key = gpui::Keystroke::parse("alt-e").unwrap();
            cx.simulate_event(KeyDownEvent {
                keystroke: key.clone(),
                is_held: true,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
            cx.run_until_parked();
            assert!(cx.debug_bounds("workspace-dialog").is_some());
            cx.simulate_keystrokes("alt-e");
        }
        frames(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.settings.is_none() && !origin.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            let selected = before.2.as_ref().unwrap();
            let controls = s.canvas_controls.borrow();
            let control = controls
                .get(&format!("node-{}", selected.as_str()))
                .unwrap();
            assert!(control.focus.is_rendered(w) && control.focus.is_focused(w));
            assert!(!s.file_busy && s.open_file_request.is_none() && s.test_panel.is_none());
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn unfiltered_templates_resources_return_restores_details_only_for_the_exact_live_session(
    cx: &mut TestAppContext,
) {
    for (locale, compact, width, height) in [
        (Locale::En, false, 960., 660.),
        (Locale::Vi, true, 352., 320.),
    ] {
        let (studio, cx) = workspace(cx);
        cx.simulate_keystrokes("a l o g enter x enter");
        cx.simulate_resize(size(px(width), px(height)));
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(compact, c);
            c.notify();
        });
        cx.run_until_parked();
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.editor().can_undo() && draft.path().is_none());
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        manager(cx);
        let index = |s: &Studio, intent: Intent| {
            s.settings
                .as_ref()
                .unwrap()
                .rows
                .iter()
                .position(|row| row.intent == intent)
                .unwrap()
        };
        let templates = studio.read_with(cx, |s, _| index(s, Intent::Templates));
        for _ in 0..templates {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let (trace, resources) = studio.read_with(cx, |s, _| {
            assert!(s.settings.as_ref().unwrap().back_target() == Some(Page::Manager));
            (
                index(s, Intent::Example(Example::Trace)),
                index(s, Intent::Resources),
            )
        });
        assert_eq!(trace, 3);
        assert!(trace < resources);
        for _ in 0..trace {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("ctrl-i");
        cx.run_until_parked();
        assert!(cx.debug_bounds("template-structure-3").is_some());
        assert!(cx.debug_bounds("template-interface-3").is_some());
        for _ in trace..resources {
            cx.simulate_keystrokes("tab");
        }
        cx.run_until_parked();

        for retired in [false, true] {
            let (old_row, old_details) = cx.update(|w, c| {
                let s = studio.read(c);
                let shelf = s.settings.as_ref().unwrap();
                let row = &shelf.controls[resources];
                let details = shelf.template_details.as_ref().unwrap();
                assert!(details.expanded && row.is_focused(w) && row.is_rendered(w));
                assert!(Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(snapshot(s), before);
                (row.clone(), details.paint.clone())
            });
            assert!(!cx.has_pending_prompt());
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            let return_index = cx.update(|w, c| {
                let s = studio.read(c);
                let child = s.settings.as_ref().unwrap();
                assert!(child.back_target() == Some(Page::Templates));
                let details = child
                    .template_details
                    .as_ref()
                    .expect("Resources has its own Starter Details");
                assert!(!details.expanded && details.paint != old_details);
                assert!(details.paint.is_rendered(w) && !old_details.is_rendered(w));
                assert_eq!(snapshot(s), before);
                index(s, Intent::Templates)
            });
            assert!(cx.debug_bounds("templates-details").is_none());
            assert!(cx.debug_bounds("resources-starter-details").is_some());
            let expected_session = if retired {
                // Same bytes and revision: only this exact document visit retires.
                studio.update(cx, |s, c| {
                    s.document_session = Rc::new(());
                    c.notify();
                    s.document_session.clone()
                })
            } else {
                session.clone()
            };
            cx.run_until_parked();
            if compact {
                let back = cx.debug_bounds("workspace-back").unwrap();
                cx.simulate_click(back.center(), Default::default());
            } else {
                for _ in 0..return_index {
                    cx.simulate_keystrokes("tab");
                }
                cx.simulate_keystrokes("enter");
            }
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let shelf = s.settings.as_ref().unwrap();
                let details = shelf.template_details.as_ref().unwrap();
                let row = &shelf.controls[resources];
                assert!(shelf.back_target() == Some(Page::Manager));
                assert!(shelf.rows[resources].intent == Intent::Resources);
                assert!(*row != old_row && row.is_rendered(w) && row.is_focused(w));
                assert!(details.paint != old_details);
                assert!(Rc::ptr_eq(&s.document_session, &expected_session));
                assert_eq!(snapshot(s), before);
                if retired {
                    assert!(
                        !details.expanded,
                        "an old document visit must not reopen Details"
                    );
                } else {
                    assert!(
                        details.expanded,
                        "returning from Resources must retain unfiltered Starter Details"
                    );
                }
            });
            studio.update_in(cx, |s, w, c| {
                s.toggle_starter_details(&old_details, w, c);
                let shelf = s.settings.as_ref().unwrap();
                assert!(shelf.template_details.as_ref().unwrap().expanded != retired);
                assert!(shelf.controls[resources].is_focused(w));
            });
            for _ in trace..resources {
                cx.simulate_keystrokes("shift-tab");
            }
            cx.run_until_parked();
            assert_eq!(cx.debug_bounds("template-structure-3").is_some(), !retired);
            assert_eq!(cx.debug_bounds("template-interface-3").is_some(), !retired);
            if !retired {
                for _ in trace..resources {
                    cx.simulate_keystrokes("tab");
                }
                cx.run_until_parked();
            }
        }

        // Display/new visit routing is passive; the existing authoring entry still prompts.
        assert!(!cx.has_pending_prompt());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert_eq!(snapshot(s), before);
            assert!(!s.file_busy && s.test_panel.is_none());
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_matches_mixed_location_only_to_the_exact_known_recent(cx: &mut TestAppContext) {
    let other = PathBuf::from("North/Archive/shared-path.lwflow");
    let wanted = PathBuf::from("South/Archive/shared-path.lwflow");
    for (locale, compact) in [(Locale::En, false), (Locale::Vi, true)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_resize(if compact {
            size(px(352.), px(320.))
        } else {
            size(px(1100.), px(780.))
        });
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(compact, c);
            // These are synthetic session-list strings, not files or fixtures.
            s.recent_workflows = vec![other.clone(), wanted.clone()];
            c.notify();
        });
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected_node().cloned(),
                s.recent_workflows.clone(),
            )
        };
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        manager(cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.run_until_parked();
        let query = if compact {
            r#""South\Archive/shared-path.lwflow""#
        } else {
            r"South\Archive/shared-path.lwflow"
        };
        cx.simulate_input(query);
        cx.run_until_parked();

        let current = |cx: &mut VisualTestContext, focused_index: usize| {
            cx.update(|w, app| {
                let s = studio.read(app);
                let form = s.settings.as_ref().unwrap();
                let view = form.manager_view().unwrap();
                let search = view.search.as_ref().unwrap();
                assert_eq!(search.input.read(app).value(), query);
                assert_eq!(search.query, query);
                assert_eq!(
                    form.rows.len(),
                    2,
                    "mixed-separator location must find only the exact known Recent"
                );
                assert!(form.rows[1].intent == Intent::Recent(wanted.clone()));
                assert!(view.find_save.is_none() && view.find_open.is_none());
                let focus: &FocusHandle = &form.controls[focused_index];
                assert!(focus.is_rendered(w) && focus.is_focused(w));
                assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
                assert!(s.open_file_request.is_none() && !s.file_busy);
            });
        };
        current(cx, 0);
        // Enter from the text field focuses the known result, not Open.
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        current(cx, 1);
        assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_paths());

        // An unrelated location is not made into a Recent or a new target.
        cx.simulate_keystrokes("shift-tab ctrl-a");
        cx.simulate_input(r"South\Archive/../Archive/shared-path.lwflow");
        cx.run_until_parked();
        cx.update(|w, app| {
            let s = studio.read(app);
            let form = s.settings.as_ref().unwrap();
            assert_eq!(form.rows.len(), 1);
            assert!(form.rows[0].intent == Intent::Search && form.controls[0].is_focused(w));
            // V27 permits an explicit file chooser on no matches, but the
            // typed location by itself is never opened or added to Recents.
            assert!(form.manager_view().unwrap().find_open.is_some());
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            assert!(s.open_file_request.is_none() && !s.file_busy);
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn compact_unfiltered_template_details_reclaim_aperture_and_keep_exact_trace_focus_on_resize(
    cx: &mut TestAppContext,
) {
    let locale = Locale::Vi;
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("a l o g enter x enter");
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update(cx, |s, c| {
        s.locale = locale;
        s.apply_theme(true, c);
        c.notify();
    });
    let frames = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
                w.simulate_next_frame(app);
            });
        }
    };
    frames(cx);
    let snapshot = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected_node().cloned(),
            draft.is_dirty(),
            s.recent_workflows.clone(),
        )
    };
    let (session, before) = studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
    assert!(before.3);
    manager(cx);
    let templates = studio.read_with(cx, |s, _| {
        s.settings
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|item| item.intent == Intent::Templates)
            .unwrap()
    });
    for _ in 0..templates {
        cx.simulate_keystrokes("tab");
    }
    cx.simulate_keystrokes("enter");
    frames(cx);
    let trace = studio.read_with(cx, |s, _| {
        let shelf = s.settings.as_ref().unwrap();
        assert!(shelf.back_target() == Some(Page::Manager));
        assert!(shelf.template_details.as_ref().is_some_and(|d| !d.expanded));
        shelf
            .rows
            .iter()
            .position(|item| item.intent == Intent::Example(Example::Trace))
            .unwrap()
    });
    assert_eq!(trace, 3);
    for _ in 0..trace {
        cx.simulate_keystrokes("tab");
    }
    frames(cx);
    let (before_height, focus) = cx.update(|w, app| {
        let s = studio.read(app);
        let shelf = s.settings.as_ref().unwrap();
        assert!(shelf.controls[trace].is_focused(w));
        let aperture = shelf.scroll.bounds().size.height;
        assert!(aperture > px(40.) && aperture < px(250.));
        (aperture, shelf.controls[trace].clone())
    });

    cx.simulate_keystrokes("ctrl-i");
    frames(cx);
    let measured_details = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
            let s = studio.read(app);
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.template_details.as_ref().is_some_and(|d| d.expanded));
            assert!(shelf.controls[trace] == focus && focus.is_focused(w) && focus.is_rendered(w));
            assert!(shelf.rows[trace].intent == Intent::Example(Example::Trace));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            shelf.scroll.bounds().size.height
        })
    };
    let expanded = measured_details(cx);
    assert!(
        expanded >= before_height + px(16.),
        "unfiltered compact Starter Details must reclaim the non-action header line: browse {before_height:?}, details {expanded:?}"
    );
    cx.update(|w, _| {
        let tree: serde_json::Value =
            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        let useful = locale.label(Msg::StartTemplatesHint);
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["role"] == "Dialog"
                && node["aria"]["description"]
                    .as_str()
                    .is_some_and(|text| text.contains(useful))
        }));
    });
    cx.simulate_resize(size(px(1320.), px(780.)));
    frames(cx);
    assert!(measured_details(cx) > expanded);
    cx.simulate_resize(size(px(352.), px(320.)));
    frames(cx);
    assert!(measured_details(cx) >= before_height + px(16.));
    assert!(cx.debug_bounds("template-interface-3").is_some());
    cx.simulate_keystrokes("ctrl-i");
    frames(cx);
    cx.update(|w, app| {
        let s = studio.read(app);
        let shelf = s.settings.as_ref().unwrap();
        assert!(shelf.template_details.as_ref().is_some_and(|d| !d.expanded));
        assert!(shelf.controls[trace] == focus && focus.is_focused(w));
        let current = shelf.scroll.bounds().size.height;
        assert!(current >= before_height - px(1.) && current <= before_height + px(1.));
        assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
    });
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

#[gpui::test]
fn resources_presentation_back_refocuses_its_exact_row_without_applying_or_launching(
    cx: &mut TestAppContext,
) {
    use super::super::run_presentation::{self as run, PresentationPreference};

    let (studio, cx) = workspace(cx);
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
                w.simulate_next_frame(app);
            });
        }
    };
    let snapshot = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected_node().cloned(),
            draft.is_dirty(),
            s.recent_workflows.clone(),
            s.run_presentation_preference(),
        )
    };
    for (locale, dark, width, height) in [
        (Locale::En, false, 960., 620.),
        (Locale::Vi, true, 352., 320.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            w.focus(&s.search_trigger, c);
            c.notify();
        });
        settle(cx);
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        assert_eq!(before.5, PresentationPreference::Ask);
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.resources");
        cx.simulate_keystrokes("enter");
        settle(cx);
        let (row, original) = studio.read_with(cx, |s, _| {
            let settings = s.settings.as_ref().unwrap();
            let row = settings
                .rows
                .iter()
                .position(|item| item.intent == Intent::ExecutionSettings)
                .unwrap();
            (row, settings.controls[row].clone())
        });
        for _ in 0..row {
            cx.simulate_keystrokes("tab");
        }
        settle(cx);
        cx.update(|w, _| assert!(original.is_rendered(w) && original.is_focused(w)));
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(cx.debug_bounds("execution-settings-dialog").is_some());

        // Stage a different presentation, display the passive preview, and
        // return to the same settings visit without admitting a run.
        cx.simulate_keystrokes("tab space tab tab enter");
        settle(cx);
        assert!(cx.debug_bounds("run-presentation-preview").is_some());
        assert!(cx.debug_bounds("run-preview-unavailable").is_some());
        assert!(cx.debug_bounds("workspace-back").is_none());
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let settings = s.settings.as_ref().unwrap();
            assert!(
                settings.run.preview.is_none() && settings.controls[run::PREVIEW].is_focused(w)
            );
            assert_eq!(settings.run.default, PresentationPreference::Visible);
            assert!(s.lab_run.is_none() && s.floating_window_id(c).is_none());
        });

        let back = cx.debug_bounds("workspace-back").expect(
            "RESOURCES_PRESENTATION_BACK_MISSING: the actual Resources visit should supply Back",
        );
        let dialog = cx.debug_bounds("execution-settings-dialog").unwrap();
        assert!(back.left() >= dialog.left() && back.right() <= dialog.right());
        assert!(back.top() >= dialog.top() && back.bottom() <= dialog.bottom());
        if dark {
            cx.simulate_keystrokes("tab tab tab");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(
                    s.settings
                        .as_ref()
                        .unwrap()
                        .controls
                        .last()
                        .unwrap()
                        .is_focused(w)
                );
            });
            cx.simulate_keystrokes("enter");
        } else {
            cx.simulate_click(back.center(), Modifiers::default());
        }
        settle(cx);
        assert!(cx.debug_bounds("execution-settings-dialog").is_none());
        assert!(cx.debug_bounds("workspace-dialog").is_some());
        let close = cx.debug_bounds("workspace-close").unwrap();
        cx.update(|w, c| {
            let s = studio.read(c);
            let resources = s.settings.as_ref().unwrap();
            let restored = &resources.controls[row];
            let mut painted = resources.scroll.bounds_for_item(row).unwrap();
            painted.origin += resources.scroll.offset();
            assert!(resources.back_target().is_none());
            assert!(resources.rows[row].intent == Intent::ExecutionSettings);
            assert!(restored != &original && restored.is_rendered(w) && restored.is_focused(w));
            assert!(painted.top() >= resources.scroll.bounds().top() - px(1.));
            assert!(painted.bottom() <= close.top() + px(1.));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            assert!(s.test_panel.is_none() && s.lab_run.is_none() && !s.file_busy);
            assert!(s.floating_window_id(c).is_none());
        });

        cx.simulate_keystrokes("enter");
        settle(cx);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.settings.as_ref().unwrap().run.default,
                PresentationPreference::Ask
            );
        });
        // Preserve the ordinary Escape contract: unlike explicit Back, it
        // still dismisses the whole Workspace to its actual external caller.
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn templates_starter_details_has_native_tab_focus_and_a_single_activation(cx: &mut TestAppContext) {
    for (locale, geometry) in [
        (Locale::En, size(px(1320.), px(820.))),
        (Locale::Vi, size(px(352.), px(320.))),
    ] {
        let (studio, cx) = workspace(cx);
        cx.simulate_resize(geometry);
        cx.simulate_accessibility_activation();
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
            )
        };
        let before = studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            snapshot(s)
        });
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("workspace.templates");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            let templates = s.settings.as_ref().unwrap();
            assert!(matches!(
                templates.rows[0].intent,
                Intent::Example(Example::Blank)
            ));
            assert!(templates.controls[0].is_focused(w));
        });
        let details = cx.debug_bounds("templates-details").unwrap();
        assert!(details.left() >= px(0.) && details.right() <= geometry.width);
        cx.simulate_keystrokes("shift-tab");
        repaint_workspace_visit(cx);
        let assert_header = |cx: &mut VisualTestContext, expanded: bool| {
            cx.update(|w, app| {
                let s = studio.read(app);
                let templates = s.settings.as_ref().unwrap();
                let details = templates.template_details.as_ref().unwrap();
                assert!(
                    details.paint.is_focused(w) && details.paint.is_rendered(w),
                    "TEMPLATE_DETAILS_HEADER_NOT_IN_NATIVE_TAB_RING",
                );
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let aria = &tree["nodes"][tree["gpui_focus"].as_str().unwrap()]["aria"];
                assert_eq!(aria["role"], "Button");
                assert_eq!(aria["label"], locale.label(TEMPLATE_DETAILS));
                assert_eq!(aria["expanded"], expanded);
                assert_eq!(details.expanded, expanded);
                assert_eq!(snapshot(s), before);
            });
        };
        assert_header(cx, false);
        let stroke = gpui::Keystroke::parse("enter").unwrap();
        for is_held in [false, true, true] {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: stroke.clone(),
                is_held,
                prefer_character_input: false,
            });
        }
        cx.simulate_event(gpui::KeyUpEvent { keystroke: stroke });
        repaint_workspace_visit(cx);
        assert_header(cx, true);
        // TestApp's simulate_keystrokes delivers a down event only. Use
        // both physical events for GPUI's native release activation.
        let space = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        repaint_workspace_visit(cx);
        assert_header(cx, true);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        repaint_workspace_visit(cx);
        assert_header(cx, false);
        cx.simulate_keystrokes("tab");
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.settings.as_ref().unwrap().controls[0].is_focused(w));
        });

        // The existing rows and footer are still in the ring. Moving
        // backwards through Details reaches Close rather than any starter.
        cx.simulate_keystrokes("shift-tab shift-tab");
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            let templates = s.settings.as_ref().unwrap();
            assert!(templates.controls.last().unwrap().is_focused(w));
            assert_eq!(snapshot(s), before);
        });
        cx.simulate_keystrokes("tab");
        repaint_workspace_visit(cx);
        assert_header(cx, false);
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
            assert_eq!(snapshot(s), before);
        });
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[gpui::test]
fn workspace_help_shelves_page_real_rows_and_return_to_exact_origin(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    let snapshot = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.selected_node().cloned(),
            draft.editor().history_state(),
            draft.is_dirty(),
            s.recent_workflows.clone(),
        )
    };
    for (locale, viewport) in [
        (Locale::En, size(px(1100.), px(660.))),
        (Locale::Vi, size(px(352.), px(320.))),
    ] {
        cx.simulate_resize(viewport);
        let (session, before) = studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            w.focus(&s.search_trigger, app);
            w.activate_window();
            app.notify();
            (s.document_session.clone(), snapshot(s))
        });
        repaint_workspace_visit(cx);
        let current = |test: &mut VisualTestContext, phase: &str| {
            test.update(|w, app| {
                let s = studio.read(app);
                let shelf = s.settings.as_ref().unwrap();
                let index = shelf
                    .controls
                    .iter()
                    .take(shelf.rows.len())
                    .position(|focus| focus.is_rendered(w) && focus.is_focused(w))
                    .unwrap_or_else(|| panic!("shelf row focus: {phase}"));
                let aperture = shelf.scroll.bounds();
                let mut row = shelf.scroll.bounds_for_item(index).unwrap();
                row.origin += shelf.scroll.offset();
                assert!(
                    row.top() >= aperture.top() - px(1.)
                        && row.bottom() <= aperture.bottom() + px(1.),
                    "{phase}: {row:?} clipped by {aperture:?}"
                );
                assert!(Rc::ptr_eq(&session, &s.document_session) && snapshot(s) == before);
                assert!(s.palette.is_none() && s.test_panel.is_none() && !s.file_busy);
                (index, shelf.rows[index].intent.clone())
            })
        };

        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.welcome");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        assert_eq!(current(cx, "Welcome entry").0, 0);
        cx.simulate_keystrokes("pagedown");
        repaint_workspace_visit(cx);
        let (welcome_page, _) = current(cx, "Welcome Page Down");
        assert!(
            welcome_page > 0,
            "WELCOME_PAGE_DOWN_DID_NOT_REVEAL_SHELF_ROW"
        );
        cx.simulate_keystrokes("pageup");
        repaint_workspace_visit(cx);
        assert_eq!(current(cx, "Welcome Page Up").0, 0);

        cx.simulate_keystrokes("end up up up");
        repaint_workspace_visit(cx);
        assert!(current(cx, "Welcome Resources opener").1 == Intent::Resources);
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        assert_eq!(current(cx, "Resources entry").0, 0);
        cx.simulate_keystrokes("shift-pagedown");
        repaint_workspace_visit(cx);
        assert_eq!(current(cx, "Modified Page Down must not take focus").0, 0);
        cx.simulate_keystrokes("pagedown");
        repaint_workspace_visit(cx);
        let (resources_page, _) = current(cx, "Resources Page Down");
        assert!(
            resources_page > 0,
            "RESOURCES_PAGE_DOWN_DID_NOT_REVEAL_SHELF_ROW"
        );
        if locale == Locale::En {
            assert!(resources_page > 1, "wide paging spans more than one row");
        }
        cx.simulate_keystrokes("pageup");
        repaint_workspace_visit(cx);
        assert_eq!(current(cx, "Resources Page Up").0, 0);
        cx.simulate_keystrokes("end enter");
        repaint_workspace_visit(cx);
        assert_eq!(current(cx, "Templates entry").0, 0);
        cx.simulate_keystrokes("pagedown");
        repaint_workspace_visit(cx);
        assert!(
            current(cx, "Templates Page Down").0 > 0,
            "TEMPLATES_PAGE_DOWN_DID_NOT_REVEAL_SHELF_ROW"
        );
        let back = cx.debug_bounds("workspace-back").unwrap();
        cx.simulate_click(back.center(), Modifiers::default());
        repaint_workspace_visit(cx);
        assert!(current(cx, "Templates Back").1 == Intent::Templates);
        let back = cx.debug_bounds("workspace-back").unwrap();
        cx.simulate_click(back.center(), Modifiers::default());
        repaint_workspace_visit(cx);
        assert!(current(cx, "Resources Back").1 == Intent::Resources);

        cx.simulate_keystrokes("end tab pagedown");
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            // Footer focus must not be pulled back to a shelf row.
            assert!(
                s.settings
                    .as_ref()
                    .unwrap()
                    .controls
                    .last()
                    .unwrap()
                    .is_focused(w)
            );
        });
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
            assert!(Rc::ptr_eq(&session, &s.document_session) && snapshot(s) == before);
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[gpui::test]
fn passive_shelf_home_end_reveals_only_current_rows_without_activating(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
                w.simulate_next_frame(app);
            });
        }
    };
    let snapshot = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected_node().cloned(),
            draft.is_dirty(),
            s.recent_workflows.clone(),
        )
    };
    for (locale, dark, width, height) in [
        (Locale::En, false, 960., 620.),
        (Locale::Vi, true, 352., 320.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            w.focus(&s.search_trigger, c);
            c.notify();
        });
        settle(cx);
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        let inspect = |cx: &mut VisualTestContext, index, intent: &Intent, message: &str| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let shelf = s.settings.as_ref().unwrap();
                let row = &shelf.controls[index];
                let aperture = shelf.scroll.bounds();
                let mut paint = shelf.scroll.bounds_for_item(index).unwrap();
                paint.origin += shelf.scroll.offset();
                assert!(row.is_rendered(w) && row.is_focused(w), "{message}");
                assert!(&shelf.rows[index].intent == intent);
                assert!(
                    paint.top() >= aperture.top() - px(1.)
                        && paint.bottom() <= aperture.bottom() + px(1.),
                    "{message}: focused row {paint:?} is clipped by {aperture:?}"
                );
                assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
                assert!(s.test_panel.is_none() && s.lab_run.is_none() && !s.file_busy);
                row.clone()
            })
        };
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.resources");
        cx.simulate_keystrokes("enter");
        settle(cx);
        let first = inspect(cx, 0, &Intent::Example(Example::Review), "Resources entry");
        let second_intent = studio.read_with(cx, |s, _| {
            s.settings.as_ref().unwrap().rows[1].intent.clone()
        });
        cx.simulate_keystrokes("up down");
        settle(cx);
        inspect(cx, 1, &second_intent, "Resources Down without activation");
        cx.simulate_keystrokes("up");
        settle(cx);
        assert_eq!(
            inspect(cx, 0, &Intent::Example(Example::Review), "Resources Up"),
            first
        );
        let end = studio.read_with(cx, |s, _| {
            let shelf = s.settings.as_ref().unwrap();
            let last = shelf.rows.len() - 1;
            assert!(shelf.rows[last].intent == Intent::Templates);
            let mut paint = shelf.scroll.bounds_for_item(last).unwrap();
            paint.origin += shelf.scroll.offset();
            if dark {
                assert!(
                    paint.bottom() > shelf.scroll.bounds().bottom() + px(1.),
                    "SETUP: the last Resources row must initially be clipped at compact size"
                );
            }
            last
        });
        cx.simulate_keystrokes("end");
        settle(cx);
        let old_end = inspect(
            cx,
            end,
            &Intent::Templates,
            "RESOURCES_END_DID_NOT_REVEAL_ROW",
        );
        cx.simulate_keystrokes("tab home");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let settings = s.settings.as_ref().unwrap();
            assert!(
                settings.controls.last().unwrap().is_focused(w),
                "Home on Close remains a footer gesture"
            );
        });
        cx.simulate_keystrokes("shift-tab home");
        settle(cx);
        assert_eq!(
            inspect(cx, 0, &Intent::Example(Example::Review), "Resources Home"),
            first
        );
        cx.simulate_keystrokes("end enter");
        settle(cx);

        let last = studio.read_with(cx, |s, _| {
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Resources));
            assert!(shelf.rows[0].intent == Intent::Example(Example::Blank));
            assert!(shelf.rows.last().unwrap().intent == Intent::Resources);
            shelf.rows.len() - 1
        });
        cx.simulate_keystrokes("end");
        settle(cx);
        inspect(cx, last, &Intent::Resources, "Templates End");
        let previous_intent = studio.read_with(cx, |s, _| {
            s.settings.as_ref().unwrap().rows[last - 1].intent.clone()
        });
        cx.simulate_keystrokes("down up");
        settle(cx);
        inspect(
            cx,
            last - 1,
            &previous_intent,
            "Templates Up without activation",
        );
        cx.simulate_keystrokes("down");
        settle(cx);
        inspect(cx, last, &Intent::Resources, "Templates Down");
        cx.simulate_keystrokes("home");
        settle(cx);
        inspect(
            cx,
            0,
            &Intent::Example(Example::Blank),
            "Templates Home must not start a draft",
        );
        cx.simulate_keystrokes("shift-tab shift-tab enter");
        settle(cx);
        let returned = inspect(
            cx,
            end,
            &Intent::Templates,
            "Back returned to exact Resources opener",
        );
        assert_ne!(returned, old_end);
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[gpui::test]
fn dirty_template_cancel_restores_exact_starter_and_disclosure_without_replacing(
    cx: &mut TestAppContext,
) {
    for (locale, dark, width, height) in [
        (Locale::En, false, 960., 620.),
        (Locale::Vi, true, 352., 320.),
    ] {
        let (studio, cx) = workspace(cx);
        let settle = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.refresh();
                    w.draw(app).clear(app);
                    w.simulate_next_frame(app);
                });
            }
        };
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected_node().cloned(),
                draft.is_dirty(),
                s.recent_workflows.clone(),
            )
        };
        cx.simulate_resize(size(px(width), px(height)));
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            c.notify();
        });
        settle(cx);
        cx.simulate_keystrokes("a l o g enter x enter");
        settle(cx);
        let (session, before) = cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.document.editable().unwrap().editor().can_undo());
            assert!(s.search_trigger.is_rendered(w));
            let caller = s.search_trigger.clone();
            w.focus(&caller, c);
            let s = studio.read(c);
            (s.document_session.clone(), snapshot(s))
        });
        assert!(before.3);

        // Cancel returns to the exact starter even when Details was closed.
        // Escape, not Cancel, dismisses the reopened shelf to Search.
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("workspace.templates");
        cx.simulate_keystrokes("enter");
        settle(cx);
        let ordinary_starter = cx.update(|w, c| {
            let s = studio.read(c);
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target().is_none());
            assert!(!shelf.template_details.as_ref().unwrap().expanded);
            assert!(shelf.rows[0].intent == Intent::Example(Example::Blank));
            let row = &shelf.controls[0];
            assert!(row.is_focused(w) && row.is_rendered(w));
            row.clone()
        });
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let shelf = s
                .settings
                .as_ref()
                .expect("Cancel restores the Templates visit");
            assert!(shelf.back_target().is_none());
            assert!(!shelf.template_details.as_ref().unwrap().expanded);
            assert!(shelf.rows[0].intent == Intent::Example(Example::Blank));
            let row = &shelf.controls[0];
            assert!(row != &ordinary_starter && row.is_focused(w) && row.is_rendered(w));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            assert!(!s.file_busy);
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
        });

        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.resources");
        cx.simulate_keystrokes("enter");
        settle(cx);
        cx.simulate_keystrokes("end enter");
        settle(cx);
        let (index, old_row, old_details) = studio.read_with(cx, |s, _| {
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Resources));
            let index = shelf
                .rows
                .iter()
                .position(|row| row.intent == Intent::Example(Example::Review))
                .unwrap();
            let details = shelf.template_details.as_ref().unwrap();
            assert!(!details.expanded);
            (index, shelf.controls[index].clone(), details.paint.clone())
        });
        for _ in 0..index {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("ctrl-i");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                s.settings
                    .as_ref()
                    .unwrap()
                    .template_details
                    .as_ref()
                    .unwrap()
                    .expanded
            );
            assert!(old_row.is_focused(w) && old_row.is_rendered(w));
        });
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(
            cx.has_pending_prompt(),
            "SETUP: exact starter must ask about the dirty draft"
        );
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let shelf = s.settings.as_ref().expect(
                "TEMPLATE_CANCEL_DROPPED_WORKSPACE: Cancel must leave the exact Templates visit",
            );
            assert!(shelf.back_target() == Some(Page::Resources));
            let details = shelf.template_details.as_ref().unwrap();
            assert!(details.expanded && details.paint != old_details);
            let row = &shelf.controls[index];
            assert!(row != &old_row && row.is_focused(w) && row.is_rendered(w));
            assert!(shelf.rows[index].intent == Intent::Example(Example::Review));
            let aperture = shelf.scroll.bounds();
            let mut paint = shelf.scroll.bounds_for_item(index).unwrap();
            paint.origin += shelf.scroll.offset();
            assert!(paint.top() >= aperture.top() - px(1.));
            assert!(paint.top() + px(32.) <= aperture.bottom());
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            assert!(s.test_panel.is_none() && s.lab_run.is_none() && !s.file_busy);
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );

        // Nothing was replayed; only a second deliberate Enter and Discard
        // may go through the incumbent starter replacement path.
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Discard));
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let expected = Example::Review.draft().unwrap();
            assert!(s.settings.is_none() && !Rc::ptr_eq(&s.document_session, &session));
            assert!(draft.document() == expected.editor().document());
            assert!(draft.path().is_none() && !draft.editor().can_undo());
            assert!(!s.file_busy && s.test_panel.is_none() && s.lab_run.is_none());
        });
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_browse_resume_find_preserves_exact_duplicate_recent_without_opening(
    cx: &mut TestAppContext,
) {
    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
                w.simulate_next_frame(app);
            });
        }
    };
    // Metadata only: this witness must not touch either file. Keeping the
    // basename identical proves resumption uses the exact Recent identity.
    let first_path = PathBuf::from("/dot6-fixture-only/north/shared-name.lwflow");
    let exact_path = PathBuf::from("/dot6-fixture-only/south/shared-name.lwflow");
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        s.recent_workflows = vec![first_path.clone(), exact_path.clone()];
        c.notify();
    });
    cx.simulate_resize(size(px(352.), px(320.)));
    settle(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
    settle(cx);
    let snapshot = |s: &Studio| {
        let d = s.document.editable().unwrap();
        (
            d.workflow_bytes(),
            d.editor().history_state(),
            d.selected_node().cloned(),
            d.path().map(PathBuf::from),
            s.recent_workflows.clone(),
        )
    };
    let (session, before) = studio.read_with(cx, |s, _| {
        assert!(s.document.editable().unwrap().is_dirty());
        (s.document_session.clone(), snapshot(s))
    });
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("help.resources");
    cx.simulate_keystrokes("enter");
    settle(cx);
    let parent = studio.read_with(cx, |s, _| {
        s.settings
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|row| row.intent == Intent::Manager)
            .unwrap()
    });
    // Resources uses the workspace Tab ring. Manager's Down handler is
    // installed only after activating the actual Resources Manager row.
    for _ in 0..parent {
        cx.simulate_keystrokes("tab");
    }
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let resources = s.settings.as_ref().expect("SETUP: still in Resources");
        assert!(resources.rows[parent].intent == Intent::Manager);
        assert!(
            resources.controls[parent].is_focused(w) && resources.controls[parent].is_rendered(w),
            "SETUP: Resources Tab reaches the exact Manager row before Enter"
        );
    });
    cx.simulate_keystrokes("enter");
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let state = s
            .settings
            .as_ref()
            .expect("SETUP: Resources opened Manager");
        assert!(state.back_target() == Some(Page::Resources));
        assert!(
            state
                .manager_view()
                .is_some_and(|view| view.search.is_none())
        );
        assert!(state.controls[0].is_focused(w) && state.controls[0].is_rendered(w));
    });
    cx.simulate_keystrokes("ctrl-f");
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let state = s.settings.as_ref().expect("SETUP: Manager remains mounted");
        let search = state
            .manager_view()
            .and_then(|view| view.search.as_ref())
            .expect("SETUP: Ctrl+F mounts Manager Find");
        assert!(search.committed(c));
        assert!(state.controls[0].is_focused(w) && state.controls[0].is_rendered(w));
    });
    cx.simulate_input("shared-name");
    settle(cx);
    cx.simulate_keystrokes("enter down");
    settle(cx);

    let exact_find = |cx: &mut VisualTestContext| {
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let find = state.manager_view().unwrap().search.as_ref().unwrap();
            assert_eq!(find.query, "shared-name");
            assert_eq!(find.input.read(c).value(), "shared-name");
            assert!(state.rows[1].intent == Intent::Recent(first_path.clone()));
            assert!(state.rows[2].intent == Intent::Recent(exact_path.clone()));
            assert!(state.controls[2].is_focused(w) && state.controls[2].is_rendered(w));
            assert!(state.back_target() == Some(Page::Resources));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
            (find.input.clone(), state.controls[2].clone())
        })
    };
    let (query, original) = exact_find(cx);
    let first_browse = studio.read_with(cx, |s, c| {
        s.settings
            .as_ref()
            .unwrap()
            .manager_find_switch_origin(s, FindSwitch::Browse, c)
            .unwrap()
            .clone()
    });
    cx.simulate_keystrokes("ctrl-shift-f");
    settle(cx);
    let first_paint = cx.update(|w, c| {
        let s = studio.read(c);
        let state = s.settings.as_ref().unwrap();
        assert!(state.manager_view().unwrap().search.is_none() && state.controls[0].is_focused(w));
        assert!(state.manager_view().unwrap().parked_find.is_some());
        state
            .manager_find_switch_origin(s, FindSwitch::Resume, c)
            .unwrap()
            .clone()
    });
    cx.simulate_resize(size(px(740.), px(520.)));
    settle(cx);
    cx.simulate_resize(size(px(352.), px(320.)));
    settle(cx);
    let resume = cx.debug_bounds("manager-resume-find").unwrap().center();
    assert!(
        cx.debug_bounds("workspace-dialog")
            .unwrap()
            .contains(&resume)
    );
    cx.simulate_click(resume, Modifiers::default());
    settle(cx);
    let (same, refreshed) = exact_find(cx);
    assert!(same == query && refreshed != original);

    studio.update_in(cx, |s, w, c| {
        s.switch_manager_find(FindSwitch::Browse, &first_browse, w, c);
    });
    let (_, still_refreshed) = exact_find(cx);
    assert_eq!(still_refreshed, refreshed);
    let browse = cx.debug_bounds("manager-browse-all").unwrap().center();
    cx.simulate_click(browse, Modifiers::default());
    settle(cx);
    studio.update_in(cx, |s, w, c| {
        s.switch_manager_find(FindSwitch::Resume, &first_paint, w, c);
        let view = s.settings.as_ref().unwrap().manager_view().unwrap();
        assert!(view.search.is_none() && view.parked_find.is_some());
    });
    let key = gpui::Keystroke::parse("ctrl-shift-f").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: key.clone(),
        is_held: true,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    settle(cx);
    assert!(cx.debug_bounds("manager-resume-find").is_some());
    cx.simulate_keystrokes("ctrl-shift-f");
    settle(cx);
    let (same, next) = exact_find(cx);
    assert!(same == query && next != refreshed);
    cx.simulate_keystrokes("ctrl-shift-f");
    settle(cx);
    cx.simulate_keystrokes("ctrl-f");
    settle(cx);
    studio.read_with(cx, |s, c| {
        let view = s.settings.as_ref().unwrap().manager_view().unwrap();
        let fresh = view.search.as_ref().unwrap();
        assert!(fresh.input != query && fresh.input.read(c).value().is_empty());
        assert!(view.parked_find.is_none());
        assert!(Rc::ptr_eq(&s.document_session, &session));
        assert_eq!(snapshot(s), before);
    });
    let back = cx.debug_bounds("workspace-back").unwrap().center();
    cx.simulate_click(back, Modifiers::default());
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        let resources = s.settings.as_ref().unwrap();
        assert!(resources.rows[parent].intent == Intent::Manager);
        assert!(
            resources.controls[parent].is_focused(w) && resources.controls[parent].is_rendered(w)
        );
        assert_eq!(snapshot(s), before);
        assert!(Rc::ptr_eq(&s.document_session, &session));
    });
    assert!(
        !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path() && !cx.has_pending_prompt()
    );
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn templates_manager_back_restores_exact_expanded_shelf_without_replacing_draft(
    cx: &mut TestAppContext,
) {
    for (locale, dark, width, height) in [
        (Locale::En, false, 960., 660.),
        (Locale::Vi, true, 352., 320.),
    ] {
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("a l o g enter x enter");
        cx.simulate_resize(size(px(width), px(height)));
        studio.update(cx, |s, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            c.notify();
        });
        cx.run_until_parked();
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.editor().can_undo() && draft.path().is_none());
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("workspace.templates");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let (trace, manager) = studio.read_with(cx, |s, _| {
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target().is_none());
            let index = |intent| {
                shelf
                    .rows
                    .iter()
                    .position(|row| row.intent == intent)
                    .unwrap()
            };
            (
                index(Intent::Example(Example::Trace)),
                index(Intent::Manager),
            )
        });
        assert!(trace < manager);
        for _ in 0..trace {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("ctrl-i");
        cx.run_until_parked();
        assert!(cx.debug_bounds("template-structure-3").is_some());
        for _ in trace..manager {
            cx.simulate_keystrokes("tab");
        }
        cx.run_until_parked();
        for retired in [false, true] {
            let (old, old_details) = cx.update(|w, c| {
                let s = studio.read(c);
                let shelf = s.settings.as_ref().unwrap();
                let row = &shelf.controls[manager];
                let details = shelf.template_details.as_ref().unwrap();
                assert!(details.expanded && row.is_rendered(w) && row.is_focused(w));
                assert!(Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(snapshot(s), before);
                (row.clone(), details.paint.clone())
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let child = s.settings.as_ref().unwrap();
                assert!(child.back_target() == Some(Page::Templates));
                assert!(child.template_details.is_none());
                assert_eq!(snapshot(s), before);
            });
            let expected = if retired {
                studio.update(cx, |s, c| {
                    s.document_session = Rc::new(());
                    c.notify();
                    s.document_session.clone()
                })
            } else {
                session.clone()
            };
            cx.run_until_parked();
            let back = cx.debug_bounds("workspace-back").unwrap();
            cx.simulate_click(back.center(), Default::default());
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let shelf = s.settings.as_ref().unwrap();
                let row = &shelf.controls[manager];
                let details = shelf.template_details.as_ref().unwrap();
                assert!(shelf.back_target().is_none());
                assert!(shelf.rows[manager].intent == Intent::Manager);
                assert!(*row != old && row.is_rendered(w) && row.is_focused(w));
                assert!(details.paint != old_details);
                assert!(Rc::ptr_eq(&s.document_session, &expected));
                assert_eq!(snapshot(s), before);
                assert!(!s.file_busy && s.test_panel.is_none());
                assert_eq!(
                    details.expanded, !retired,
                    "Back must keep Starter Details only in the original draft visit"
                );
            });
            assert!(!cx.has_pending_prompt());
        }
    }
}

#[gpui::test]
fn welcome_open_chooser_cancel_returns_to_exact_welcome_opener(cx: &mut TestAppContext) {
    welcome_open_refusal_preserves_visit(cx, WelcomeOpenRefusal::ChooserCancel);
}

#[gpui::test]
fn welcome_open_dirty_cancel_after_file_selection_returns_to_exact_opener(cx: &mut TestAppContext) {
    welcome_open_refusal_preserves_visit(cx, WelcomeOpenRefusal::DirtyCancel);
}

#[gpui::test]
fn welcome_open_malformed_workflow_keeps_diagnostic_and_requires_explicit_retry(
    cx: &mut TestAppContext,
) {
    welcome_open_refusal_preserves_visit(cx, WelcomeOpenRefusal::Malformed);
}

#[derive(Clone, Copy)]
enum WelcomeOpenRefusal {
    ChooserCancel,
    DirtyCancel,
    Malformed,
}

fn welcome_open_refusal_preserves_visit(cx: &mut TestAppContext, refusal: WelcomeOpenRefusal) {
    let root = tempfile::tempdir().unwrap();
    let [selected_path, _] = duplicate_workflows(root.path());
    let malformed = root.path().join("malformed.lwflow");
    fs::write(&malformed, b"{ malformed fixture").unwrap();
    for (locale, compact, width, height) in [
        (Locale::En, false, 960., 660.),
        (Locale::Vi, true, 352., 320.),
    ] {
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_keystrokes("a l o g enter x enter");
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(compact, c);
            w.focus(&s.search_trigger, c);
            c.notify();
        });
        let settle = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.refresh();
                    w.draw(app).clear(app);
                    w.simulate_next_frame(app);
                });
            }
        };
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            assert!(d.is_dirty() && d.editor().can_undo() && d.path().is_none());
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected_node().cloned(),
                s.recent_workflows.clone(),
            )
        };
        settle(cx);
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.welcome");
        cx.simulate_keystrokes("enter");
        settle(cx);
        cx.simulate_keystrokes("tab");
        settle(cx);
        let retired = cx.update(|w, c| {
            let s = studio.read(c);
            let welcome = s.settings.as_ref().unwrap();
            assert!(welcome.rows[1].intent == Intent::Open && welcome.back_target().is_none());
            assert!(welcome.controls[1].is_focused(w) && welcome.controls[1].is_rendered(w));
            welcome.controls[1].clone()
        });
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(
            cx.did_prompt_for_paths() && !cx.has_pending_prompt() && !cx.did_prompt_for_new_path()
        );
        studio.read_with(cx, |s, _| {
            assert!(s.settings.is_none() && s.file_busy && s.open_file_request.is_some());
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
        });
        if matches!(refusal, WelcomeOpenRefusal::ChooserCancel) {
            cx.simulate_path_prompt_response(|_| None);
        } else {
            let (path, answer) = match refusal {
                WelcomeOpenRefusal::DirtyCancel => (&selected_path, Msg::Cancel),
                WelcomeOpenRefusal::Malformed => (&malformed, Msg::Discard),
                WelcomeOpenRefusal::ChooserCancel => unreachable!(),
            };
            cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
            settle(cx);
            assert!(cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
            studio.read_with(cx, |s, _| {
                assert!(s.settings.is_none() && s.file_busy && s.open_file_request.is_none());
                assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            });
            cx.simulate_prompt_answer(locale.label(answer));
        }
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let welcome = s
                .settings
                .as_ref()
                .expect("WELCOME_OPEN_REFUSAL_LOST_VISIT");
            if matches!(refusal, WelcomeOpenRefusal::Malformed) {
                let error = Document::open(malformed.clone()).err().unwrap().to_string();
                let expected = locale.format(Pattern::OpenFailed { error });
                assert!(s.error);
                assert_eq!(s.status_text().as_ref(), expected);
            }
            assert!(welcome.rows[1].intent == Intent::Open && welcome.back_target().is_none());
            let fresh = &welcome.controls[1];
            assert!(*fresh != retired && fresh.is_rendered(w) && fresh.is_focused(w));
            let aperture = welcome.scroll.bounds();
            let mut bounds = welcome.scroll.bounds_for_item(1).unwrap();
            bounds.origin += welcome.scroll.offset();
            assert!(
                bounds.top() >= aperture.top() - px(1.)
                    && bounds.bottom() <= aperture.bottom() + px(1.)
            );
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
            assert!(!s.file_busy && s.open_file_request.is_none() && s.test_panel.is_none());
        });
        assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
        if matches!(refusal, WelcomeOpenRefusal::Malformed) {
            assert!(!cx.did_prompt_for_paths(), "no implicit chooser retry");
            cx.simulate_keystrokes("enter");
            settle(cx);
            assert!(cx.did_prompt_for_paths());
            cx.simulate_path_prompt_response(|_| Some(vec![selected_path.clone()]));
            settle(cx);
            assert!(cx.has_pending_prompt());
            cx.simulate_prompt_answer(locale.label(Msg::Discard));
            settle(cx);
            studio.read_with(cx, |s, _| {
                assert!(s.settings.is_none() && !s.error && !s.file_busy);
                assert!(!Rc::ptr_eq(&s.document_session, &session));
                assert_eq!(s.document.path(), Some(selected_path.as_path()));
                assert_ne!(s.recent_workflows, before.3);
                assert!(!s.recent_workflows.contains(&malformed));
            });
            continue;
        }
        cx.simulate_keystrokes("escape");
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session) && snapshot(s) == before);
        });
    }
}

#[gpui::test]
fn welcome_order_code_to_typed_library_add_retains_exact_result_in_memory(cx: &mut TestAppContext) {
    use super::super::Phase;
    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = workspace(cx);
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |_, w, _| w.activate_window());
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
                w.simulate_next_frame(app);
            });
        }
    };
    let command = |cx: &mut VisualTestContext, id: &str| {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input(id);
        cx.simulate_keystrokes("enter");
        settle(cx);
    };
    let snapshot = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.editor().undo_depth())
    };
    settle(cx);
    command(cx, "help.welcome");
    let template_index = studio.read_with(cx, |s, _| {
        s.settings
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .position(|row| row.intent == Intent::Example(Example::OrderCode))
            .unwrap()
    });
    for _ in 0..template_index {
        cx.simulate_keystrokes("tab");
    }
    settle(cx);
    cx.update(|w, c| {
        assert!(studio.read(c).settings.as_ref().unwrap().controls[template_index].is_focused(w))
    });
    cx.simulate_keystrokes("enter");
    settle(cx);
    if cx.has_pending_prompt() {
        cx.simulate_prompt_answer(Locale::En.label(Msg::Discard));
        settle(cx);
    }
    let (starter_session, before) = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(s.settings.is_none() && d.path().is_none());
        assert_eq!(d.document().id().as_str(), "test_portable_text");
        assert_eq!(d.document().body().len(), 1);
        assert_eq!(d.document().variables()[0].id.as_str(), "clean_code");
        (s.document_session.clone(), snapshot(s))
    });
    if cx.update(|w, c| studio.read(c).show_panel(super::super::Panel::Actions, w)) {
        command(cx, "view.actions");
    }
    command(cx, "view.actions");
    cx.update(|w, c| assert!(studio.read(c).library_search.focus_handle(c).is_focused(w)));
    let search = studio.read_with(cx, |s, c| s.library_search.focus_handle(c));
    cx.simulate_input("text.trim");
    settle(cx);
    cx.simulate_keystrokes("down");
    settle(cx);
    let result = cx.update(|w, c| {
        let s = studio.read(c);
        let row = &s.library_rows[&("text.trim", 1)];
        assert!(row.is_focused(w) && row.is_rendered(w));
        row.clone()
    });
    cx.simulate_keystrokes("enter");
    settle(cx);
    let output = cx.update(|w, c| {
        let s = studio.read(c);
        let picker = s
            .picker
            .as_ref()
            .expect("actual Library stages typed Configuration");
        let Phase::Bindings(form) = &picker.phase else {
            panic!("typed Trim BindingForm")
        };
        let controls = form.controls(c);
        assert!(controls[0].is_focused(w) && controls.len() >= 2);
        assert_eq!(snapshot(s), before);
        controls.last().unwrap().clone()
    });
    cx.simulate_input("  Đơn 2026  ");
    for _ in 0..4 {
        if cx.update(|w, _| output.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("tab");
        settle(cx);
    }
    cx.update(|w, _| assert!(output.is_focused(w) && output.is_rendered(w)));
    cx.simulate_keystrokes("space");
    settle(cx);
    let add = cx.debug_bounds("commit-insert").expect("actual Add footer");
    cx.simulate_click(add.center(), Default::default());
    settle(cx);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert_eq!(s.library_search.focus_handle(c), search);
        assert_eq!(s.library_search.value(c), "text.trim");
        assert!(result.is_focused(w) && result.is_rendered(w));
    });
    studio.read_with(cx, |s, _| {
        assert!(s.picker.is_none() && s.test_panel.is_none());
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body().len(), 2);
        assert_eq!(d.editor().undo_depth(), before.1 + 1);
        assert!(Rc::ptr_eq(&s.document_session, &starter_session) && d.path().is_none());
        let state = snapshot(s);
        let value: serde_json::Value = serde_json::from_slice(&state.0).unwrap();
        let node = value["body"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["action"] == "text.trim")
            .unwrap();
        assert_eq!(node["inputs"]["text"]["value"]["value"], "  Đơn 2026  ");
        assert_eq!(node["outputs"]["text"], "clean_code");
    });
    assert!(
        !cx.did_prompt_for_new_path() && !cx.did_prompt_for_paths() && !cx.has_pending_prompt()
    );
}

#[gpui::test]
fn read_only_manager_browse_cancel_preserves_exact_in_memory_visit(test: &mut TestAppContext) {
    read_only_manager_browse_preserves_visit(test, Locale::En, false);
}

#[gpui::test]
fn read_only_manager_refusal_allows_explicit_retry_without_reopening_itself(
    test: &mut TestAppContext,
) {
    read_only_manager_browse_preserves_visit(test, Locale::En, true);
    read_only_manager_browse_preserves_visit(test, Locale::Vi, true);
}

fn read_only_manager_browse_preserves_visit(
    test: &mut TestAppContext,
    locale: Locale,
    refuse_first: bool,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    const FUTURE: &[u8] =
        include_bytes!("../../crates/lensweft-editor/tests/fixtures/future.lwflow");
    let OpenedWorkflow::ReadOnly(workflow) = decode(FUTURE).unwrap() else {
        panic!("future fixture must remain read-only");
    };
    let path = PathBuf::from("manager-open-cancel-in-memory.lwflow");
    let (studio, cx) = workspace(test);
    cx.simulate_accessibility_activation();
    if locale == Locale::Vi {
        cx.simulate_resize(size(px(480.), px(350.)));
    }
    let (session, recents) = studio.update_in(cx, |s, w, c| {
        w.activate_window();
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(
            Document::ReadOnly {
                path: path.clone(),
                workflow,
            },
            "Read-only fixture",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
        (s.document_session.clone(), s.recent_workflows.clone())
    });
    repaint_workspace_visit(cx);
    manager(cx);
    cx.simulate_keystrokes("tab");
    repaint_workspace_visit(cx);
    let mut lease = None;
    for attempt in 0..2 {
        let refused = refuse_first && attempt == 0;
        let retired = cx.update(|w, c| {
            let s = studio.read(c);
            let manager = s.settings.as_ref().expect("exact Manager visit");
            assert!(manager.manager_view().is_some() && manager.rows[1].intent == Intent::Open);
            assert!(manager.controls[1].is_focused(w) && manager.controls[1].is_rendered(w));
            manager.controls[1].clone()
        });
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        assert!(cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        let next_lease = studio.read_with(cx, |s, _| {
            assert!(s.settings.is_none() && s.file_busy);
            assert!(Rc::ptr_eq(&session, &s.document_session));
            s.open_file_request.clone().expect("canonical Open lease")
        });
        assert!(
            lease
                .as_ref()
                .is_none_or(|old| !Rc::ptr_eq(old, &next_lease))
        );
        // Empty destination fails in absolute_destination before any filesystem access.
        cx.simulate_path_prompt_response(|_| refused.then(|| vec![PathBuf::new()]));
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let manager = s
                .settings
                .as_ref()
                .expect("READ_ONLY_MANAGER_BROWSE_IN_MEMORY_LOST_VISIT");
            let message = locale.label(Msg::Source(
                "Could not open the selected workflow. Choose another file.",
                "Không thể mở quy trình đã chọn. Hãy chọn tệp khác.",
            ));
            let ax: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let alerts = ax["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter(|node| node["aria"]["role"] == "Alert" && node["aria"]["label"] == message)
                .count();
            assert_eq!(alerts, usize::from(refused));
            assert_eq!(s.error, refused);
            let fresh = &manager.controls[1];
            assert!(manager.manager_view().is_some() && manager.rows[1].intent == Intent::Open);
            assert!(fresh != &retired && fresh.is_focused(w) && fresh.is_rendered(w));
            assert!(!s.file_busy && s.open_file_request.is_none());
            assert!(Rc::ptr_eq(&session, &s.document_session));
            assert_eq!(s.recent_workflows, recents);
            assert_eq!(s.document.path(), Some(path.as_path()));
            let Document::ReadOnly { workflow, .. } = &s.document else {
                panic!("Cancel replaced the read-only workflow");
            };
            assert_eq!(workflow.original_bytes(), FUTURE);
        });
        assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_paths());
        lease = Some(next_lease);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn ordinary_starter_cancel_restores_exact_shelf_opener_after_reflow(cx: &mut TestAppContext) {
    for (locale, width, height, resized, shelf, sample, welcome_tabs) in [
        (
            Locale::En,
            1320.,
            820.,
            640.,
            Page::Templates,
            Example::Review,
            "tab tab tab",
        ),
        (
            Locale::Vi,
            352.,
            320.,
            1024.,
            Page::Resources,
            Example::OrderCode,
            "tab tab tab tab",
        ),
    ] {
        let (studio, cx) = workspace(cx);
        cx.simulate_keystrokes("a l o g enter x enter");
        cx.simulate_resize(size(px(width), px(height)));
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            assert!(d.is_dirty() && d.editor().can_undo() && d.path().is_none());
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let (session, before) = studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            w.activate_window();
            w.focus(&s.search_trigger, app);
            app.notify();
            (s.document_session.clone(), snapshot(s))
        });
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.welcome");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes(welcome_tabs);
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);

        cx.simulate_keystrokes("tab");
        repaint_workspace_visit(cx);
        let sample_intent = Intent::Example(sample);
        let (index, retired) = cx.update(|w, app| {
            let s = studio.read(app);
            let shelf = s.settings.as_ref().unwrap();
            assert!(shelf.back_target() == Some(Page::Welcome));
            assert!(!shelf.template_details.as_ref().unwrap().expanded);
            let index = shelf
                .rows
                .iter()
                .position(|r| r.intent == sample_intent)
                .unwrap();
            let focus = shelf.controls[index].clone();
            assert!(focus.is_rendered(w) && focus.is_focused(w));
            (index, focus)
        });
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        assert!(cx.has_pending_prompt());
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        studio.read_with(cx, |s, _| {
            assert!(s.settings.is_none() && s.file_busy);
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
        });
        cx.simulate_resize(size(px(resized), px(560.)));
        repaint_workspace_visit(cx);
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            let returned = s
                .settings
                .as_ref()
                .expect("ORDINARY_STARTER_CANCEL_DID_NOT_RESTORE_SHELF");
            assert!(returned.rows[index].intent == sample_intent);
            assert!(returned.back_target() == Some(Page::Welcome));
            assert!(!returned.template_details.as_ref().unwrap().expanded);
            let fresh = &returned.controls[index];
            assert!(fresh != &retired && fresh.is_rendered(w) && fresh.is_focused(w));
            let mut rect = returned.scroll.bounds_for_item(index).unwrap();
            rect.origin += returned.scroll.offset();
            assert!(returned.scroll.bounds().contains(&rect.center()));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
            assert!(!s.file_busy && s.open_file_request.is_none());
        });
        let back = cx.debug_bounds("workspace-back").unwrap();
        cx.simulate_click(back.center(), Default::default());
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            let welcome = s.settings.as_ref().unwrap();
            assert!(welcome.back_target().is_none());
            let welcome_opener = if shelf == Page::Templates {
                Intent::Templates
            } else {
                Intent::Resources
            };
            let index = welcome
                .rows
                .iter()
                .position(|r| r.intent == welcome_opener)
                .unwrap();
            assert!(
                welcome.controls[index].is_rendered(w) && welcome.controls[index].is_focused(w)
            );
            assert_eq!(snapshot(s), before);
        });
        assert!(
            !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path() && !cx.has_pending_prompt()
        );
    }
}

#[gpui::test]
fn resources_starter_cancel_keeps_trace_opener_and_welcome_back(cx: &mut TestAppContext) {
    for (locale, width, height) in [(Locale::En, 960., 620.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            c.notify();
        });
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("a l o g enter x enter");
        repaint_workspace_visit(cx);
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            assert!(draft.is_dirty() && draft.editor().can_undo());
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected_node().cloned(),
                s.recent_workflows.clone(),
            )
        };
        let (session, before) = cx.update(|w, c| {
            let search = studio.read(c).search_trigger.clone();
            w.focus(&search, c);
            let s = studio.read(c);
            (s.document_session.clone(), snapshot(s))
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.welcome");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        let navigate = |cx: &mut VisualTestContext, intent: Intent| {
            let index = studio.read_with(cx, |s, _| {
                s.settings
                    .as_ref()
                    .unwrap()
                    .rows
                    .iter()
                    .position(|row| row.intent == intent)
                    .unwrap()
            });
            for _ in 0..index {
                cx.simulate_keystrokes("tab");
            }
            repaint_workspace_visit(cx);
            cx.update(|w, c| {
                let row = &studio.read(c).settings.as_ref().unwrap().controls[index];
                assert!(row.is_focused(w) && row.is_rendered(w));
                (index, row.clone())
            })
        };
        let (parent, old_parent) = navigate(cx, Intent::Resources);
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        let expected = Intent::Example(Example::Trace);
        let (index, old_trace) = navigate(cx, expected.clone());
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s
                .settings
                .as_ref()
                .expect("RESOURCES_TRACE_CANCEL_LOST_WORKSPACE_VISIT");
            let fresh = &state.controls[index];
            assert!(state.rows[index].intent == expected);
            assert!(state.back_target() == Some(Page::Welcome));
            assert!(fresh != &old_trace && fresh.is_focused(w) && fresh.is_rendered(w));
            assert!(Rc::ptr_eq(&session, &s.document_session) && snapshot(s) == before);
        });
        let back = cx.debug_bounds("workspace-back").unwrap();
        cx.simulate_click(back.center(), Default::default());
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let fresh = &state.controls[parent];
            assert!(
                state.rows[parent].intent == Intent::Resources && state.back_target().is_none()
            );
            assert!(fresh != &old_parent && fresh.is_focused(w) && fresh.is_rendered(w));
            assert!(Rc::ptr_eq(&session, &s.document_session) && snapshot(s) == before);
        });
    }
}

#[cfg(debug_assertions)]
fn held_workspace_footer_is_retired_on_document_replacement(cx: &mut TestAppContext, back: bool) {
    use gpui::MouseButton;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_resize(size(px(width), px(height)));
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let (session, wire) = studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            w.activate_window();
            w.focus(&s.search_trigger, app);
            app.notify();
            (
                s.document_session.clone(),
                s.document.editable().unwrap().workflow_bytes(),
            )
        });
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.resources");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("end enter");
        repaint_workspace_visit(cx);
        let selector = if back {
            "workspace-back"
        } else {
            "workspace-close"
        };
        let point = cx.debug_bounds(selector).unwrap().center();
        let footer_focus = |s: &Studio| {
            let templates = s
                .settings
                .as_ref()
                .expect("fresh Templates shelf stays open");
            assert!(templates.back_target() == Some(Page::Resources));
            templates.controls[templates.rows.len() + usize::from(!back)].clone()
        };
        let retired = studio.read_with(cx, |s, _| footer_focus(s));
        cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());

        let (fresh, before) = studio.update_in(cx, |s, w, app| {
            let OpenedWorkflow::Editable(decoded) = decode(&wire).unwrap() else {
                panic!("synthetic draft must decode");
            };
            if back {
                // Replace the whole visit before a frame can remove its
                // former button. The new Back occupies the same rectangle.
                s.close_settings(false, w, app);
            }
            s.replace_document(
                Document::Editable(Box::new(Draft::new(decoded))),
                "",
                w,
                app,
            );
            if back {
                w.focus(&s.search_trigger, app);
                s.open_resources(w, app);
                let templates = s
                    .settings
                    .as_ref()
                    .unwrap()
                    .rows
                    .iter()
                    .position(|row| row.intent == Intent::Templates)
                    .unwrap();
                s.choose_setting(templates, w, app);
            } else {
                // Preserve the same shelf and control handles to isolate the
                // distinct document-session fence on the Close button.
                w.focus(&s.settings.as_ref().unwrap().controls[0], app);
            }
            assert!(!Rc::ptr_eq(&session, &s.document_session));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), wire);
            (footer_focus(s), snapshot(s))
        });
        assert_eq!(fresh == retired, !back);
        repaint_workspace_visit(cx);
        let after = cx.debug_bounds(selector).unwrap();
        assert!(
            after.contains(&point),
            "replacement paints over the held pointer"
        );
        cx.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
        repaint_workspace_visit(cx);
        studio.read_with(cx, |s, _| {
            if back {
                assert!(
                    s.settings.as_ref().and_then(Settings::back_target) == Some(Page::Resources),
                    "HELD_WORKSPACE_BACK_NAVIGATED_REPLACEMENT",
                );
            } else {
                assert!(
                    s.settings.is_some(),
                    "HELD_WORKSPACE_CLOSE_DISMISSED_REPLACEMENT"
                );
            }
            assert!(footer_focus(s) == fresh);
            assert_eq!(snapshot(s), before);
        });

        cx.simulate_click(after.center(), Modifiers::default());
        repaint_workspace_visit(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            if back {
                let resources = s
                    .settings
                    .as_ref()
                    .expect("fresh Back returns to Resources");
                assert!(resources.back_target().is_none());
                let opener = resources
                    .rows
                    .iter()
                    .position(|row| row.intent == Intent::Templates)
                    .unwrap();
                assert!(resources.controls[opener].is_focused(w));
            } else {
                assert!(
                    s.settings.is_none(),
                    "fresh Close dismisses the current shelf"
                );
            }
            assert_eq!(snapshot(s), before);
            assert!(!s.file_busy && s.open_file_request.is_none());
        });
        assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn workspace_held_back_cannot_pop_same_position_replacement(cx: &mut TestAppContext) {
    held_workspace_footer_is_retired_on_document_replacement(cx, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn workspace_held_close_cannot_dismiss_same_wire_replacement(cx: &mut TestAppContext) {
    held_workspace_footer_is_retired_on_document_replacement(cx, false);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn workspace_alt_left_returns_one_passive_level_to_its_exact_opener(cx: &mut TestAppContext) {
    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_resize(size(px(width), px(height)));
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let before = studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            snapshot(s)
        });
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.welcome");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("tab tab tab tab");
        repaint_workspace_visit(cx);
        let opener = |cx: &mut VisualTestContext, expected: Intent, back: Option<Page>| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let settings = s.settings.as_ref().expect("Workspace stays mounted");
                assert!(settings.back_target() == back);
                let index = settings
                    .rows
                    .iter()
                    .position(|row| row.intent == expected)
                    .unwrap();
                let focus = &settings.controls[index];
                assert!(focus.is_rendered(w) && focus.is_focused(w));
                assert_eq!(snapshot(s), before);
                focus.clone()
            })
        };
        let welcome_resources = opener(cx, Intent::Resources, None);
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("end");
        repaint_workspace_visit(cx);
        let resources_templates = opener(cx, Intent::Templates, Some(Page::Welcome));
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        opener(cx, Intent::Example(Example::Blank), Some(Page::Resources));
        assert!(cx.debug_bounds("workspace-back").is_some());

        let left = gpui::Keystroke::parse("alt-left").unwrap();
        let down = |cx: &mut VisualTestContext, is_held| {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: left.clone(),
                is_held,
                prefer_character_input: false,
            });
            repaint_workspace_visit(cx);
        };
        let up = |cx: &mut VisualTestContext| {
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: left.clone(),
            });
            repaint_workspace_visit(cx);
        };
        down(cx, false);
        studio.read_with(cx, |s, _| {
            assert!(
                s.settings.as_ref().unwrap().back_target() == Some(Page::Welcome),
                "WORKSPACE_ALT_LEFT_DID_NOT_RETURN_ONE_LEVEL",
            );
        });
        let fresh_templates = opener(cx, Intent::Templates, Some(Page::Welcome));
        assert!(fresh_templates != resources_templates);
        down(cx, true);
        assert!(opener(cx, Intent::Templates, Some(Page::Welcome)) == fresh_templates);
        up(cx);

        down(cx, false);
        up(cx);
        let fresh_resources = opener(cx, Intent::Resources, None);
        assert!(fresh_resources != welcome_resources);
        down(cx, false);
        up(cx);
        assert!(opener(cx, Intent::Resources, None) == fresh_resources);
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
            assert!(!s.file_busy && s.open_file_request.is_none());
            assert_eq!(snapshot(s), before);
        });
        assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn focused_starter_details_escape_collapses_before_dismissing_workspace(cx: &mut TestAppContext) {
    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        for (command, selector) in [
            ("workspace.templates", "templates-details"),
            ("help.resources", "resources-starter-details"),
        ] {
            let (studio, cx) = workspace(cx);
            cx.simulate_resize(size(px(width), px(height)));
            let snapshot = |s: &Studio| {
                let draft = s.document.editable().unwrap();
                (
                    draft.workflow_bytes(),
                    draft.editor().history_state(),
                    draft.selected.clone(),
                )
            };
            let before = studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
                snapshot(s)
            });
            repaint_workspace_visit(cx);
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input(command);
            cx.simulate_keystrokes("enter shift-tab");
            repaint_workspace_visit(cx);
            assert!(cx.debug_bounds(selector).is_some());
            let same_visit = |cx: &mut VisualTestContext, expanded| {
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let settings = s
                        .settings
                        .as_ref()
                        .expect("FOCUSED_STARTER_DETAILS_ESCAPE_CLOSED_WORKSPACE");
                    let details = settings.template_details.as_ref().unwrap();
                    assert!(settings.back_target().is_none());
                    assert!(details.paint.is_rendered(w) && details.paint.is_focused(w));
                    assert_eq!(details.expanded, expanded);
                    assert_eq!(snapshot(s), before);
                    details.paint.clone()
                })
            };
            let visit = same_visit(cx, false);
            let key_down = |cx: &mut VisualTestContext, key: &'static str, is_held| {
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse(key).unwrap(),
                    is_held,
                    prefer_character_input: false,
                });
                repaint_workspace_visit(cx);
            };
            let key_up = |cx: &mut VisualTestContext, key: &'static str| {
                cx.simulate_event(gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse(key).unwrap(),
                });
                repaint_workspace_visit(cx);
            };
            key_down(cx, "enter", false);
            key_up(cx, "enter");
            assert!(same_visit(cx, true) == visit);

            key_down(cx, "escape", false);
            assert!(same_visit(cx, false) == visit);
            for _ in 0..2 {
                key_down(cx, "escape", true);
                assert!(same_visit(cx, false) == visit);
            }
            key_up(cx, "escape");
            assert!(same_visit(cx, false) == visit);

            key_down(cx, "escape", false);
            key_up(cx, "escape");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.settings.is_none() && s.search_trigger.is_focused(w));
                assert!(!s.file_busy && s.open_file_request.is_none());
                assert_eq!(snapshot(s), before);
            });
            assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_paths());
        }
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn resources_inspects_real_starter_metadata_and_restores_its_disclosure(cx: &mut TestAppContext) {
    for (locale, width, height) in [(Locale::En, 1320., 820.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_resize(size(px(width), px(height)));
        cx.simulate_accessibility_activation();
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                s.recent_workflows.clone(),
            )
        };
        let before = studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            snapshot(s)
        });
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.resources");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        let details = cx
            .debug_bounds("resources-starter-details")
            .expect("RESOURCES_STARTER_METADATA_HAS_NO_ENTRY");
        assert!(details.left() >= px(0.) && details.right() <= px(width));
        if locale == Locale::Vi {
            cx.simulate_click(details.center(), Default::default());
        } else {
            cx.simulate_keystrokes("ctrl-i");
        }
        repaint_workspace_visit(cx);
        let inspect = |cx: &mut VisualTestContext, opener: Option<Intent>| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let resources = s.settings.as_ref().expect("Resources stays mounted");
                let details = resources.template_details.as_ref().unwrap();
                assert!(details.expanded && details.paint.is_rendered(w));
                assert!(!s.file_busy && s.open_file_request.is_none());
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for (example, has_declarations) in [
                    (Example::Review, false),
                    (Example::OrderCode, true),
                    (Example::Trace, true),
                ] {
                    let (summary, declarations) = s.template_structure(example);
                    let title = example.title(locale);
                    assert_eq!(!declarations.is_empty(), has_declarations);
                    assert!(
                        nodes.values().any(|node| {
                            let aria = &node["aria"];
                            aria["role"] == "Button"
                                && aria["label"].as_str().is_some_and(|text| {
                                    text.starts_with(title)
                                        && text.contains(&summary)
                                        && declarations.iter().all(|line| text.contains(line))
                                })
                        }),
                        "authored starter fields remain available without loading a document"
                    );
                }
                if let Some(opener) = opener {
                    let index = resources
                        .rows
                        .iter()
                        .position(|row| row.intent == opener)
                        .unwrap();
                    assert!(resources.controls[index].is_focused(w));
                }
                assert_eq!(snapshot(s), before);
                details.paint.clone()
            })
        };
        let resources = inspect(cx, None);
        cx.simulate_keystrokes("end enter");
        repaint_workspace_visit(cx);
        assert!(cx.debug_bounds("templates-details").is_some());
        studio.read_with(cx, |s, _| {
            let templates = s.settings.as_ref().unwrap();
            assert!(templates.back_target() == Some(Page::Resources));
            assert!(!templates.template_details.as_ref().unwrap().expanded);
        });
        let back = cx.debug_bounds("workspace-back").unwrap();
        cx.simulate_click(back.center(), Default::default());
        repaint_workspace_visit(cx);
        let returned = inspect(cx, Some(Intent::Templates));
        assert!(returned != resources);
        cx.simulate_keystrokes("home tab tab tab enter");
        repaint_workspace_visit(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.palette.is_some() && s.settings.is_none())
        });
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
        let remounted = inspect(cx, Some(Intent::Commands));
        assert!(remounted != returned && remounted != resources);
        assert!(
            !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path() && !cx.has_pending_prompt()
        );
    }
}

#[gpui::test]
fn resources_command_search_escape_restores_exact_row_and_welcome_trail(cx: &mut TestAppContext) {
    for (locale, width, height) in [(Locale::En, 960., 620.), (Locale::Vi, 352., 320.)] {
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
        });
        repaint_workspace_visit(cx);
        let (session, before) = studio.read_with(cx, |s, _| {
            (
                s.document_session.clone(),
                s.document.editable().unwrap().workflow_bytes(),
            )
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("help.welcome");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("tab tab tab tab enter");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("tab tab tab");
        repaint_workspace_visit(cx);
        let old = cx.update(|w, c| {
            let s = studio.read(c);
            let resources = s.settings.as_ref().unwrap();
            assert!(resources.back_target() == Some(Page::Welcome));
            assert!(resources.rows[3].intent == Intent::Commands);
            let handle = &resources.controls[3];
            assert!(handle.is_focused(w) && handle.is_rendered(w));
            handle.clone()
        });
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.palette.is_some() && s.settings.is_none())
        });
        cx.simulate_input("draft.test");
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.palette.is_none() && s.test_panel.is_none());
            let returned = s
                .settings
                .as_ref()
                .expect("RESOURCES_COMMAND_ESCAPE_LOST_VISIT");
            let fresh = &returned.controls[3];
            assert!(returned.back_target() == Some(Page::Welcome));
            assert!(returned.rows[3].intent == Intent::Commands);
            assert!(fresh != &old && fresh.is_rendered(w) && fresh.is_focused(w));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        let back = cx.debug_bounds("workspace-back").unwrap();
        cx.simulate_click(back.center(), Default::default());
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let welcome = s.settings.as_ref().unwrap();
            assert!(welcome.back_target().is_none() && welcome.rows[4].intent == Intent::Resources);
            assert!(welcome.controls[4].is_rendered(w) && welcome.controls[4].is_focused(w));
        });
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_no_matches_opens_explicit_file_and_restores_cancelled_visit(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let selected = fixture.path().canonicalize().unwrap().join("manual.lwflow");
    let bytes = Example::Review.draft().unwrap().to_bytes().unwrap();
    fs::write(&selected, &bytes).unwrap();
    let (studio, cx) = workspace(cx);
    cx.simulate_keystrokes("a l o g enter x enter");
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.file_trigger, c);
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        c.notify();
    });
    cx.run_until_parked();
    let snapshot = |s: &Studio| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty() && d.path().is_none());
        (
            d.workflow_bytes(),
            d.editor().history_state(),
            d.selected.clone(),
            s.recent_workflows.clone(),
        )
    };
    let (original, session) =
        studio.read_with(cx, |s, _| (snapshot(s), s.document_session.clone()));
    manager(cx);
    cx.simulate_keystrokes("ctrl-f ctrl-shift-o");
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths());
    cx.simulate_input("no matching authored workflow");
    cx.run_until_parked();

    let retained = |cx: &mut VisualTestContext| {
        cx.update(|w, c| {
            let s = studio.read(c);
            let held = s.settings.as_ref().unwrap();
            let search = held.manager_view().unwrap().search.as_ref().unwrap();
            let (open, _) = held
                .manager_find_open_origin(s, c)
                .expect("no-match Find must offer a real file chooser");
            assert!(open.is_rendered(w) && search.input.focus_handle(c).is_focused(w));
            assert_eq!(
                search.input.read(c).value(),
                "no matching authored workflow"
            );
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), original);
            (search.input.clone(), open.clone())
        })
    };
    let (input, original_paint) = retained(cx);
    let button = cx.debug_bounds("manager-find-open").unwrap();
    assert!(
        cx.debug_bounds("workspace-dialog")
            .unwrap()
            .contains(&button.center())
    );
    cx.simulate_click(button.center(), Default::default());
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    let (same_input, fresh_paint) = retained(cx);
    assert!(same_input == input && fresh_paint != original_paint);
    studio.update_in(cx, |s, w, c| {
        s.open_manager_find_file(&original_paint, w, c)
    });
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths());
    for (answer, cancelled) in [(Msg::Cancel, true), (Msg::Discard, false)] {
        cx.simulate_keystrokes("ctrl-shift-o");
        cx.run_until_parked();
        assert!(cx.did_prompt_for_paths() && !cx.has_pending_prompt());
        cx.simulate_path_prompt_response(|_| Some(vec![selected.clone()]));
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(Locale::Vi.label(answer));
        cx.run_until_parked();
        if cancelled {
            assert!(retained(cx).0 == input);
        }
    }
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.path(), Some(selected.as_path()));
        assert!(!d.is_dirty() && s.settings.is_none() && !s.file_busy);
        assert!(!Rc::ptr_eq(&s.document_session, &session));
    });
    assert_eq!(fs::read(&selected).unwrap(), bytes);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_find_active_saved_location_returns_to_same_document_not_duplicate(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let paths = duplicate_workflows(fixture.path());
    let (studio, cx) = workspace(cx);
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        s.recent_workflows = paths.to_vec();
        w.focus(&s.file_trigger, c);
        c.notify();
    });
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.run_until_parked();
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("West");
    cx.simulate_keystrokes("enter space");
    cx.run_until_parked();
    let (session, before) = studio.read_with(cx, |s, _| {
        assert_eq!(s.document.path(), Some(paths[1].as_path()));
        assert_eq!(s.recent_workflows, [paths[1].clone(), paths[0].clone()]);
        let d = s.document.editable().unwrap();
        (
            s.document_session.clone(),
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            ),
        )
    });
    manager(cx);
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input(r#""West\Đơn hàng.lwflow""#);
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let held = s.settings.as_ref().unwrap();
        assert_eq!(
            held.rows.len(),
            2,
            "known saved location must find the active workflow"
        );
        assert!(held.rows[1].intent == Intent::Close && held.controls[0].is_focused(w));
        let tree: serde_json::Value =
            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        let path = paths[1].to_string_lossy();
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["label"].as_str().is_some_and(|label| {
                label.contains(path.as_ref())
                    && label.contains(Locale::Vi.label(Msg::ManagerActive))
            })
        }));
    });
    assert!(cx.debug_bounds("manager-active-folder-1").is_some());
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|w, c| assert!(studio.read(c).settings.as_ref().unwrap().controls[1].is_focused(w)));
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert!(s.settings.is_none() && !s.file_busy && s.open_file_request.is_none());
        assert!(Rc::ptr_eq(&s.document_session, &session));
        assert_eq!(s.document.path(), Some(paths[1].as_path()));
        assert_eq!(s.recent_workflows, [paths[1].clone(), paths[0].clone()]);
        let d = s.document.editable().unwrap();
        assert_eq!(
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone()
            ),
            before
        );
    });
    assert!(!cx.did_prompt_for_paths() && !cx.has_pending_prompt());
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_browse_malformed_open_reports_inline_and_keeps_exact_retry(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let malformed = root.join("malformed.lwflow");
    let known = root.join("known.lwflow");
    let invalid_bytes = b"not a Lensweft workflow";
    let valid_bytes = Example::Review.draft().unwrap().to_bytes().unwrap();
    fs::write(&malformed, invalid_bytes).unwrap();
    fs::write(&known, &valid_bytes).unwrap();
    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = workspace(cx);
    cx.update(|w, _| w.activate_window());
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("a l o g enter x enter");
    let snapshot = |s: &Studio| {
        let d = s.document.editable().unwrap();
        assert!(d.path().is_none() && d.is_dirty());
        (
            d.workflow_bytes(),
            d.editor().history_state(),
            d.selected.clone(),
            s.recent_workflows.clone(),
        )
    };
    for (locale, dark, width, height) in [
        (Locale::En, false, 1024., 768.),
        (Locale::Vi, true, 352., 320.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            s.recent_workflows = vec![known.clone()];
            w.focus(&s.file_trigger, c);
            c.notify();
        });
        repaint_workspace_visit(cx);
        let (session, before) =
            studio.read_with(cx, |s, _| (s.document_session.clone(), snapshot(s)));
        manager_from_workbench(&studio, cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("known");
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        let exact_recent = |state: &Settings| {
            state
                .rows
                .iter()
                .position(|row| matches!(&row.intent, Intent::Recent(path) if path == &known))
                .expect("exact Recent search result")
        };
        let parked = cx.update(|w, c| {
            let state = studio.read(c).settings.as_ref().unwrap();
            let search = state.manager_view().unwrap().search.as_ref().unwrap();
            let control = &state.controls[exact_recent(state)];
            assert!(control.is_focused(w) && control.is_rendered(w));
            search.input.clone()
        });
        cx.simulate_keystrokes("ctrl-shift-f");
        repaint_workspace_visit(cx);
        assert!(cx.debug_bounds("manager-explicit-open-error").is_none());
        let old_open = studio.read_with(cx, |s, _| {
            let state = s.settings.as_ref().unwrap();
            assert!(state.rows[1].intent == Intent::Open);
            state.controls[1].clone()
        });
        let row = cx.debug_bounds("workspace-row-1").unwrap();
        cx.simulate_click(row.center(), Default::default());
        repaint_workspace_visit(cx);
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![malformed.clone()]));
        repaint_workspace_visit(cx);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Discard));
        repaint_workspace_visit(cx);
        let alert = cx
            .debug_bounds("manager-explicit-open-error")
            .expect("R3_MANAGER_EXPLICIT_OPEN_ERROR_NOT_VISIBLE");
        assert!(
            cx.debug_bounds("workspace-dialog")
                .unwrap()
                .contains(&alert.center())
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let view = state.manager_view().unwrap();
            assert!(state.controls[1].is_focused(w) && state.controls[1].is_rendered(w));
            assert!(state.controls[1] != old_open);
            assert!(
                view.search.is_none() && view.parked_find.as_ref().unwrap().search.input == parked
            );
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
        });
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| None);
        repaint_workspace_visit(cx);
        assert!(cx.debug_bounds("manager-explicit-open-error").is_none());
        cx.simulate_keystrokes("ctrl-shift-f");
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(state.manager_view().unwrap().search.as_ref().unwrap().input == parked);
            let control = &state.controls[exact_recent(state)];
            assert!(control.is_focused(w) && control.is_rendered(w));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s), before);
        });
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
    }
    assert_eq!(fs::read(malformed).unwrap(), invalid_bytes);
    assert_eq!(fs::read(known).unwrap(), valid_bytes);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_browse_saves_exact_current_workflow_without_losing_parked_find(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    for (locale, width, height, drift) in [
        (Locale::En, 1320., 820., false),
        (Locale::Vi, 352., 320., false),
        (Locale::Vi, 352., 320., true),
    ] {
        let path = folder
            .path()
            .join(format!("workspace-active-{locale:?}-{drift}.lwflow"));
        Draft::sample().save_as(&path).unwrap();
        let path = path.canonicalize().unwrap();
        let (studio, cx) = workspace(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::open(path.clone()).unwrap(), "Fixture", w, c);
            s.remember_workflow(c);
            c.notify();
        });
        cx.simulate_keystrokes("a l o g enter x enter");
        repaint_workspace_visit(cx);
        let snapshot = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
            )
        };
        let (before, session) = studio.read_with(cx, |s, _| {
            assert!(s.document.editable().unwrap().is_dirty());
            (snapshot(s), s.document_session.clone())
        });
        let authored_id = studio.read_with(cx, |s, _| {
            s.document
                .editable()
                .unwrap()
                .document()
                .id()
                .as_str()
                .to_owned()
        });
        manager_from_workbench(&studio, cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input(&authored_id);
        cx.simulate_keystrokes("enter");
        repaint_workspace_visit(cx);
        let query = studio.read_with(cx, |s, _| {
            s.settings
                .as_ref()
                .unwrap()
                .manager_view()
                .unwrap()
                .search
                .as_ref()
                .unwrap()
                .input
                .clone()
        });
        cx.simulate_keystrokes("ctrl-shift-f");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("home");
        repaint_workspace_visit(cx);
        let save = cx
            .debug_bounds("manager-browse-save")
            .expect("MANAGER_BROWSE_SAVE_CURRENT_CONTROL_MISSING");
        let old = cx.update(|w, c| {
            let state = studio.read(c).settings.as_ref().unwrap();
            assert!(state.rows[0].intent == Intent::Close && state.controls[0].is_focused(w));
            state.controls[0].clone()
        });
        let other = Example::OrderCode.draft().unwrap().to_bytes().unwrap();
        if drift {
            fs::write(&path, &other).unwrap();
        }
        if locale == Locale::En {
            cx.simulate_click(save.center(), Default::default());
        } else {
            cx.simulate_keystrokes("alt-s");
        }
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let view = state.manager_view().unwrap();
            assert!(view.current(s) && view.search.is_none());
            assert!(view.parked_find.as_ref().unwrap().search.input == query);
            assert_eq!(snapshot(s), before);
            assert!(Rc::ptr_eq(&session, &s.document_session));
            assert_eq!(s.document.path(), Some(path.as_path()));
            assert!(state.controls[0].is_focused(w) && state.controls[0].is_rendered(w));
            assert_eq!(s.document.editable().unwrap().is_dirty(), drift);
            if drift {
                assert!(state.controls[0] == old);
                assert_eq!(
                    view.find_save_error.as_deref(),
                    Some(locale.label(Msg::SaveExternalChange))
                );
            } else {
                assert!(state.controls[0] != old && !old.is_rendered(w));
                assert!(view.find_save_error.is_none());
            }
        });
        if drift {
            assert_eq!(fs::read(&path).unwrap(), other);
            assert!(cx.debug_bounds("manager-save-error").is_some());
        } else {
            assert_eq!(fs::read(&path).unwrap(), before.0);
            assert!(cx.debug_bounds("manager-browse-save").is_none());
            cx.simulate_keystrokes("ctrl-shift-f");
            repaint_workspace_visit(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let state = s.settings.as_ref().unwrap();
                assert!(state.manager_view().unwrap().search.as_ref().unwrap().input == query);
                assert!(state.rows[1].intent == Intent::Close && state.controls[1].is_focused(w));
                assert_eq!(snapshot(s), before);
            });
        }
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn manager_shows_missing_recent_before_templates_with_stable_focus(app: &mut TestAppContext) {
    for (locale, dark, width, height) in crate::ui::dialog::test_viewports() {
        let (studio, cx) = workspace(app);
        cx.simulate_resize(size(px(width), px(height)));
        let dir = tempfile::tempdir().unwrap();
        let recent = dir.path().join("prior.lwflow");
        let active = dir.path().join("current.lwflow");
        Draft::sample().save_as(&recent).unwrap();
        Draft::sample().save_as(&active).unwrap();
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            s.load_fixture(recent.clone(), w, c);
            s.load_fixture(active.clone(), w, c);
        });
        fs::remove_file(&recent).unwrap();
        manager(cx);
        cx.simulate_keystrokes("tab tab");
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            assert!(state.controls[2].is_focused(w));
            assert!(state.rows[2].intent == Intent::Recent(recent.clone()));
            assert!(state.rows[3].intent == Intent::Templates);
            assert!(state.rows[4].intent == Intent::Settings);
            assert!(s.recent_history.opened.contains_key(&recent));
            assert!(s.recent_history.missing.contains(&recent));
        });
        assert!(cx.debug_bounds("manager-recent-time-2").is_some());
        cx.simulate_keystrokes("tab enter");
        repaint_workspace_visit(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.settings.as_ref().unwrap().back_target() == Some(Page::Manager))
        });
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_locates_the_exact_filtered_recent_in_browse_and_resumes_find(cx: &mut TestAppContext) {
    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = workspace(cx);
    cx.update(|w, _| w.activate_window());
    cx.simulate_accessibility_activation();
    let first = PathBuf::from("/fixtures/north/shared-name.lwflow");
    let exact = PathBuf::from("/fixtures/south/shared-name.lwflow");
    let snapshot = |s: &Studio, _: &gpui::App| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected.clone(),
            draft.is_dirty(),
            s.recent_workflows.clone(),
        )
    };
    for (locale, dark, width, height) in crate::ui::dialog::test_viewports() {
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            s.recent_workflows = std::iter::once(first.clone())
                .chain((0..4).map(|index| {
                    PathBuf::from(format!("/fixtures/other-{index}/unrelated.lwflow"))
                }))
                .chain(std::iter::once(exact.clone()))
                .collect();
            w.focus(&s.file_trigger, c);
            c.notify();
        });
        repaint_workspace_visit(cx);
        let before = studio.read_with(cx, snapshot);
        let session = studio.read_with(cx, |s, _| s.document_session.clone());
        manager_from_workbench(&studio, cx);
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input("shared-name");
        repaint_workspace_visit(cx);
        cx.simulate_keystrokes("ctrl-shift-l");
        cx.update(|w, c| {
            let state = studio.read(c).settings.as_ref().unwrap();
            assert!(state.manager_view().unwrap().search.is_some());
            assert!(
                state.controls[0].is_focused(w),
                "Locate must leave editable query focus alone"
            );
        });
        cx.simulate_keystrokes("enter down");
        repaint_workspace_visit(cx);
        let field = cx.update(|w, c| {
            let state = studio.read(c).settings.as_ref().unwrap();
            assert!(state.rows[1].intent == Intent::Recent(first.clone()));
            assert!(state.rows[2].intent == Intent::Recent(exact.clone()));
            assert!(state.controls[2].is_focused(w) && state.controls[2].is_rendered(w));
            state
                .manager_view()
                .unwrap()
                .search
                .as_ref()
                .unwrap()
                .input
                .clone()
        });
        let shortcut = gpui::Keystroke::parse("ctrl-shift-l").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: shortcut.clone(),
            is_held: true,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: shortcut,
        });
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let state = studio.read(c).settings.as_ref().unwrap();
            assert!(state.manager_view().unwrap().search.is_some());
            assert!(state.controls[2].is_focused(w));
        });
        if dark {
            let show = cx.debug_bounds("manager-show-2").unwrap();
            cx.simulate_click(show.center(), Default::default());
        } else {
            cx.simulate_keystrokes("ctrl-shift-l");
        }
        repaint_workspace_visit(cx);
        let (list, row) = cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let view = state.manager_view().unwrap();
            assert!(
                view.search.is_none(),
                "R3_MANAGER_LOCATE_RECENT_DID_NOT_ENTER_BROWSE"
            );
            let parked = view.parked_find.as_ref().unwrap();
            assert!(parked.target == Some(Intent::Recent(exact.clone())));
            assert!(parked.search.input == field);
            let index = state
                .rows
                .iter()
                .position(|row| row.intent == Intent::Recent(exact.clone()))
                .unwrap();
            assert!(state.controls[index].is_focused(w) && state.controls[index].is_rendered(w));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s, c), before);
            (state.scroll.bounds(), format!("workspace-row-{index}"))
        });
        assert_eq!(row, "workspace-row-7");
        assert!(list.contains(&cx.debug_bounds("workspace-row-7").unwrap().center()));
        assert!(
            !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path() && !cx.has_pending_prompt()
        );
        let resume = cx.debug_bounds("manager-resume-find").unwrap().center();
        cx.simulate_click(resume, Modifiers::default());
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let state = s.settings.as_ref().unwrap();
            let find = state.manager_view().unwrap().search.as_ref().unwrap();
            assert!(find.input == field);
            assert_eq!(find.query, "shared-name");
            assert!(state.rows[2].intent == Intent::Recent(exact.clone()));
            assert!(state.controls[2].is_focused(w) && state.controls[2].is_rendered(w));
            let ax = w.debug_a11y_tree_json().unwrap();
            assert!(ax.contains(if locale == Locale::En {
                "Ctrl+Shift+L: locate in Browse"
            } else {
                "Ctrl+Shift+L: định vị trong danh sách duyệt"
            }));
            assert!(Rc::ptr_eq(&s.document_session, &session));
            assert_eq!(snapshot(s, c), before);
        });
        cx.simulate_keystrokes("escape");
        repaint_workspace_visit(cx);
        assert!(studio.read_with(cx, |s, _| s.settings.is_none()));
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_restart_remove_and_clear_only_change_device_history(app: &mut TestAppContext) {
    use super::super::preferences::Store;
    app.update(crate::ui::init_studio_kit);
    for (locale, dark, width, height) in crate::ui::dialog::test_viewports() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("prefs");
        let paths = ["first.lwflow", "second.lwflow"].map(|name| dir.path().join(name));
        let bytes = Draft::sample().workflow_bytes();
        for path in &paths {
            fs::write(path, &bytes).unwrap();
        }
        let mut store = RecentStore::load(prefs.clone());
        for (i, path) in paths.iter().enumerate() {
            store
                .edit(&RecentEdit::Visit(path, (60 + i as u64) * 60_000_000, None))
                .unwrap();
        }
        drop(store);
        app.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let source = Store::load(prefs.clone());
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, source));
        cx.simulate_resize(size(px(width), px(height)));
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, _, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
        });
        manager_from_workbench(&studio, cx);
        cx.simulate_keystrokes("tab tab");
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.recent_workflows, [paths[1].clone(), paths[0].clone()]);
            let ax = w.debug_a11y_tree_json().unwrap();
            assert!(ax.contains("1970-01-01") && ax.contains("second.lwflow"));
            assert!(!ax.contains("01:01 UTC"));
            assert!(ax.contains(dir.path().to_str().unwrap()));
        });
        if dark {
            cx.simulate_keystrokes("delete");
        } else {
            let remove = cx.debug_bounds("manager-remove-2").unwrap();
            cx.simulate_click(remove.center(), Default::default());
        }
        repaint_workspace_visit(cx);
        studio.update(cx, |s, c| {
            assert_eq!(s.recent_workflows, [paths[0].clone()]);
            s.attach_preferences(Store::load(prefs.clone()), c);
            assert_eq!(s.recent_workflows, [paths[0].clone()]);
            s.locale = locale;
            s.apply_theme(dark, c);
        });
        if dark {
            let clear = cx.debug_bounds("manager-clear-1").unwrap();
            cx.simulate_click(clear.center(), Default::default());
        } else {
            cx.simulate_keystrokes("ctrl-shift-delete");
        }
        repaint_workspace_visit(cx);
        studio.update(cx, |s, c| {
            assert!(s.recent_workflows.is_empty());
            s.attach_preferences(Store::load(prefs), c);
            assert!(s.recent_workflows.is_empty());
            assert!(s.document.path().is_none());
        });
        for path in paths {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_locate_missing_cancel_then_open_replacement(app: &mut TestAppContext) {
    app.update(crate::ui::init_studio_kit);
    for (locale, dark, width, height) in crate::ui::dialog::test_viewports() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("prior.lwflow");
        let moved = dir.path().join("moved.lwflow");
        Draft::sample().save_as(&moved).unwrap();
        let bytes = fs::read(&moved).unwrap();
        let (studio, cx) = workspace(app);
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, _, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            s.recent_workflows = vec![missing.clone()];
        });
        manager_from_workbench(&studio, cx);
        cx.simulate_keystrokes("tab tab enter");
        repaint_workspace_visit(cx);
        assert!(cx.debug_bounds("manager-recent-open-error").is_some());
        assert!(cx.debug_bounds("manager-remove-2").is_some());
        cx.simulate_keystrokes("alt-l");
        repaint_workspace_visit(cx);
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| None);
        repaint_workspace_visit(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.settings.as_ref().unwrap().controls[2].is_focused(w));
            assert_eq!(s.recent_workflows, std::slice::from_ref(&missing));
        });
        let locate = cx.debug_bounds("manager-locate-2").unwrap();
        cx.simulate_click(locate.center(), Default::default());
        repaint_workspace_visit(cx);
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![moved.clone()]));
        repaint_workspace_visit(cx);
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.path(), Some(moved.as_path()));
            assert_eq!(s.recent_workflows, std::slice::from_ref(&moved));
            assert!(s.settings.is_none());
        });
        assert_eq!(fs::read(&moved).unwrap(), bytes);
        assert!(!missing.exists());
    }
}

#[test]
fn recent_elapsed_labels_use_whole_days_and_then_only_the_date() {
    let stamp = 3_600_000_000;
    for (minutes, en, vi) in [
        (1439, "1439 min ago", "1439 phút trước"),
        (1440, "Yesterday", "Hôm qua"),
        (2880, "2 days ago", "2 ngày trước"),
        (43199, "29 days ago", "29 ngày trước"),
        (43200, "1970-01-01", "1970-01-01"),
    ] {
        let now = stamp + minutes * 60_000_000;
        assert_eq!(RecentHistory::elapsed_label(Locale::En, stamp, now), en);
        assert_eq!(RecentHistory::elapsed_label(Locale::Vi, stamp, now), vi);
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn manager_reports_bad_history_once_without_hiding_open_or_blocking_preferences(
    app: &mut TestAppContext,
) {
    use super::super::{Side, preferences::Store};
    app.update(crate::ui::init_studio_kit);
    for (bad, reason) in [
        ("{", Access::Corrupt),
        (r#"{"version":2,"recents":[]}"#, Access::Unsupported),
        ("", Access::Unavailable),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let history = dir.path().join("recent-workflows.json");
        let prefs = dir.path().join("ui-prefs.json");
        if bad.is_empty() {
            fs::create_dir(&history).unwrap();
        } else {
            fs::write(&history, bad).unwrap();
        }
        fs::write(
            &prefs,
            r#"{"version":1,"theme":"dark","locale":"vi","docks":{"left":{"size":270}}}"#,
        )
        .unwrap();
        let path = dir.path().join("known.lwflow");
        Draft::sample().save_as(&path).unwrap();
        let (studio, cx) = workspace(app);
        studio.update_in(cx, |s, w, c| {
            w.activate_window();
            s.attach_preferences(Store::load(dir.path().into()), c);
            assert_eq!(s.preference_access(), Access::Writable);
            assert_eq!(s.recent_history.store.as_ref().unwrap().access, reason);
            assert!(s.dark && s.locale == Locale::Vi);
            assert_eq!(s.workbench.pref(Side::Left).size, 270);
            s.accept_layout(s.workbench.key_resize(Side::Left, 1, false));
            s.apply_theme(false, c);
            s.save_preferences(true);
        });
        let data: serde_json::Value = serde_json::from_slice(&fs::read(&prefs).unwrap()).unwrap();
        assert_eq!(data["docks"]["left"]["size"], 278);
        assert_eq!(data["theme"], "light");
        assert_eq!(data["locale"], "vi");
        assert!(data.get("recents").is_none());
        for first in [true, false] {
            studio.update_in(cx, |s, w, c| s.load_file(path.clone(), w, c));
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                assert!(!s.error);
                let opened = s.locale.format(Pattern::Opened {
                    title: s.document.title(),
                });
                assert_eq!(s.status_text().as_ref(), opened.as_str());
            });
            manager_from_workbench(&studio, cx);
            assert_eq!(cx.debug_bounds("manager-history-warning").is_some(), first);
            cx.simulate_keystrokes("escape");
            repaint_workspace_visit(cx);
        }
        if bad.is_empty() {
            assert!(history.is_dir());
        } else {
            assert_eq!(fs::read_to_string(history).unwrap(), bad);
        }
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[path = "review2_recents_test.rs"]
mod review2_recents;
