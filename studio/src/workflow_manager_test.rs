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

#[gpui::test]
fn recent_files_are_bounded_and_revalidated_before_replacing_a_draft(cx: &mut TestAppContext) {
    let (studio, cx) = workspace(cx);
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
        manager(cx);
        if missing {
            fs::remove_file(&recent).unwrap();
        } else {
            fs::write(&recent, b"not a workflow").unwrap();
        }
        cx.simulate_keystrokes("tab tab tab tab enter");
        cx.simulate_prompt_answer("Discard");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.error && !s.file_busy && draft.is_dirty() && draft.editor().can_undo());
            assert_eq!(draft.document(), &before);
            assert_eq!(s.recent_workflows[1], recent);
        });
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
