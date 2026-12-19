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
        cx.simulate_keystrokes("enter home down down enter");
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
    cx.simulate_keystrokes("a enter x enter");
    let edited = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty() && draft.editor().can_undo());
        draft.document().clone()
    });
    for answer in ["Cancel", "Discard"] {
        manager(cx);
        cx.simulate_keystrokes("tab tab enter");
        let review = cx.debug_bounds("workspace-row-1").unwrap();
        cx.simulate_click(review.center(), Default::default());
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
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
    cx.simulate_keystrokes("tab tab tab tab enter");
    cx.simulate_prompt_answer("Discard");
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
        let caller = s.view_trigger.clone();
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
        cx.update(|w, c| studio.update(c, |s, c| s.load_file(path, w, c)));
    }
    let recent = studio.read_with(cx, |s, _| {
        assert_eq!(s.recent_workflows.len(), RECENT_LIMIT);
        assert_eq!(s.document.path(), Some(s.recent_workflows[0].as_path()));
        s.recent_workflows[1].clone()
    });
    cx.simulate_keystrokes("a enter x enter");
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
    for missing in [false, true] {
        manager_from_workbench(&studio, cx);
        if missing {
            fs::remove_file(&recent).unwrap();
        } else {
            fs::write(&recent, b"not a workflow").unwrap();
        }
        cx.simulate_keystrokes("tab tab tab tab enter");
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer("Discard");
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
                w.focus(&s.view_trigger, c);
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
            assert!(s.settings.is_none() && s.view_trigger.is_focused(w));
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

    cx.simulate_keystrokes("a enter x enter");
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
    cx.simulate_keystrokes("a enter x enter");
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
        (Locale::En, "Save and continue", None),
        (Locale::Vi, "Lưu và tiếp tục", Some(occupied.clone())),
        (Locale::Vi, "Lưu và tiếp tục", Some(saved.clone())),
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
                w.focus(&s.view_trigger, c);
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
            assert!(s.settings.is_none() && s.view_trigger.is_focused(w));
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
                w.focus(&s.view_trigger, c);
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
            assert!(s.settings.is_none() && s.view_trigger.is_focused(w));
            assert_eq!((s.locale, s.dark), (locale, dark));
        });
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
    cx.simulate_keystrokes("a enter x enter");
    let before = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(d.is_dirty() && d.editor().can_undo());
        (
            d.document().clone(),
            d.editor().history_state(),
            d.selected.clone(),
        )
    });
    for answer in ["Cancel", "Save and continue"] {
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
    cx.simulate_keystrokes("a enter x enter");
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
    cx.simulate_keystrokes("a enter x enter");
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
        cx.simulate_prompt_answer("Save and continue");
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
    cx.simulate_keystrokes("a enter x enter");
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
                s.view_trigger.clone(),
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
            let caller = s.view_trigger.clone();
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
    cx.simulate_keystrokes("a enter x enter");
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
    cx.simulate_keystrokes("a enter x enter");
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.view_trigger, c);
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
            assert_eq!(failed, missing.as_path());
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
    cx.simulate_keystrokes("a enter x enter");
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.view_trigger, c);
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
            assert_eq!(failed, missing.as_path());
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
        cx.simulate_prompt_answer("Lưu và tiếp tục");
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
    cx.simulate_keystrokes("a enter y enter");
    cx.run_until_parked();
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.apply_theme(true, c);
        w.focus(&s.view_trigger, c);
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
    cx.simulate_keystrokes("a enter z enter");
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
        session: Rc::new(()),
        draft: None,
        current: None,
        recent: pinned.clone(),
        search: None,
        failed_recent: None,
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
