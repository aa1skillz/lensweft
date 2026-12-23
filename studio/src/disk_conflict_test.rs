use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, app| {
        w.refresh();
        w.draw(app).clear(app);
    });
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    frame(cx);
}

fn regions(cx: &mut VisualTestContext) -> [(&'static str, gpui::Bounds<Pixels>); 2] {
    ["designer-step-count", "designer-camera-strip"].map(|part| {
        let bounds = cx.debug_bounds(part);
        (part, bounds.unwrap_or_else(|| panic!("missing {part}")))
    })
}

fn edit(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        let target = draft.target_after_selection();
        draft.insert(&target, &LOG, "mine").unwrap();
        c.notify();
    });
}

fn bytes(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<u8> {
    studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
}

/// An open saved file, and other valid bytes someone else could write.
fn opened(
    app: &mut TestAppContext,
    locale: Locale,
    viewport: gpui::Size<Pixels>,
) -> (
    Entity<Studio>,
    &mut VisualTestContext,
    tempfile::TempDir,
    std::path::PathBuf,
    Vec<u8>,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(viewport);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("order.lwflow");
    let mut other = Draft::sample();
    let target = other.target_after_selection();
    other.insert(&target, &LOG, "theirs").unwrap();
    let theirs = other.workflow_bytes();
    let mut draft = Draft::sample();
    draft.save_as(&path).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
    });
    frame(cx);
    (studio, cx, folder, path, theirs)
}

#[gpui::test]
fn a_changed_file_is_kept_and_offers_a_copy_or_a_confirmed_reload(app: &mut TestAppContext) {
    for (locale, viewport) in [
        (Locale::En, size(px(1320.), px(820.))),
        (Locale::Vi, size(px(640.), px(430.))),
    ] {
        let (studio, cx, folder, path, theirs) = opened(app, locale, viewport);
        assert!(cx.debug_bounds("disk-conflict").is_none());
        edit(&studio, cx);
        frame(cx);
        let whole = regions(cx);
        std::fs::write(&path, &theirs).unwrap();
        cx.simulate_keystrokes("ctrl-s");
        frame(cx);
        let mine = bytes(&studio, cx);
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        let bar = cx.debug_bounds("disk-conflict").unwrap();
        for part in [
            "disk-conflict-message",
            "disk-conflict-save-as",
            "disk-conflict-reload",
        ] {
            let bounds = cx.debug_bounds(part).unwrap();
            assert!(
                bounds.left() >= bar.left()
                    && bounds.right() <= bar.right()
                    && bounds.top() >= bar.top()
                    && bounds.bottom() <= bar.bottom(),
                "{part}"
            );
        }

        // The bar takes its height from the workbench and hides none of it.
        let after = regions(cx);
        for ((part, before), (_, now)) in whole.iter().zip(&after) {
            assert_eq!(before.size.width, now.size.width, "{part}");
        }
        assert_eq!(after[0].1.size, whole[0].1.size, "the Designer header");
        assert!(after[0].1.top() >= bar.bottom());
        let header = cx.debug_bounds("designer-canvas-header").unwrap();
        let canvas = cx.debug_bounds("designer-scroll").unwrap();
        assert!(
            canvas.top() >= header.bottom(),
            "{canvas:?} over {header:?}"
        );
        assert_eq!(after[1].1, whole[1].1, "the camera strip stays put");

        // Cancel keeps the draft and the choices.
        click(cx, "disk-conflict-reload");
        assert_eq!(
            cx.pending_prompt().unwrap().0,
            locale.label(RELOAD_DISCARDS)
        );
        cx.simulate_prompt_answer(locale.label(Msg::Cancel));
        frame(cx);
        assert_eq!(bytes(&studio, cx), mine);
        assert!(cx.debug_bounds("disk-conflict").is_some());

        // A copy keeps the draft, leaves the other file and settles it.
        click(cx, "disk-conflict-save-as");
        let copy = folder.path().join("mine.lwflow");
        cx.simulate_new_path_selection(|_| Some(copy.clone()));
        frame(cx);
        assert!(cx.debug_bounds("disk-conflict").is_none());
        assert_eq!(std::fs::read(&copy).unwrap(), mine);
        assert_eq!(std::fs::read(&path).unwrap(), theirs);

        // Reload takes the file on disk, after the same confirmation.
        edit(&studio, cx);
        std::fs::write(&copy, &theirs).unwrap();
        cx.simulate_keystrokes("ctrl-s");
        frame(cx);
        let focus = studio.read_with(cx, |s, _| s.disk_conflict.as_ref().unwrap().reload.clone());
        cx.update(|w, app| w.focus(&focus, app));
        frame(cx);
        cx.simulate_keystrokes("enter");
        frame(cx);
        cx.simulate_prompt_answer(locale.label(Msg::Discard));
        frame(cx);
        assert_eq!(bytes(&studio, cx), theirs);
        assert!(cx.debug_bounds("disk-conflict").is_none());
        studio.read_with(cx, |s, _| {
            assert!(!s.document.editable().unwrap().is_dirty());
            assert!(s.disk_conflict_state().is_none());
        });
    }
}

#[gpui::test]
fn a_clean_draft_reloads_at_once_and_an_unreadable_file_changes_nothing(app: &mut TestAppContext) {
    let (studio, cx, _folder, path, theirs) = opened(app, Locale::En, size(px(1320.), px(820.)));
    let mine = bytes(&studio, cx);
    std::fs::write(&path, b"not a workflow").unwrap();
    cx.simulate_keystrokes("ctrl-s");
    frame(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.document_status().contains("Changed on disk"));
        assert!(!s.document_status().contains("No unsaved changes"));
    });
    click(cx, "disk-conflict-reload");
    assert!(!cx.has_pending_prompt());
    assert_eq!(bytes(&studio, cx), mine);
    assert!(studio.read_with(cx, |s, _| s.error));
    assert!(cx.debug_bounds("disk-conflict").is_some());

    std::fs::write(&path, &theirs).unwrap();
    click(cx, "disk-conflict-reload");
    assert_eq!(bytes(&studio, cx), theirs);
    assert!(cx.debug_bounds("disk-conflict").is_none());
}

#[gpui::test]
fn a_missing_file_offers_only_a_new_one_and_another_document_shows_nothing(
    app: &mut TestAppContext,
) {
    let (studio, cx, _folder, path, _) = opened(app, Locale::En, size(px(1320.), px(820.)));
    std::fs::remove_file(&path).unwrap();
    cx.simulate_keystrokes("ctrl-s");
    frame(cx);
    assert!(!path.exists(), "a refused Save recreates nothing");
    assert!(cx.debug_bounds("disk-conflict-save-as").is_some());
    assert!(cx.debug_bounds("disk-conflict-reload").is_none());
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::sample())), "", w, c);
    });
    frame(cx);
    assert!(cx.debug_bounds("disk-conflict").is_none());
}

/// Save against a file someone else rewrote.
fn refuse(cx: &mut VisualTestContext, path: &Path, theirs: &[u8]) {
    std::fs::write(path, theirs).unwrap();
    cx.simulate_keystrokes("ctrl-s");
    frame(cx);
}

#[gpui::test]
fn another_refused_save_keeps_the_keyboard_on_the_bar(app: &mut TestAppContext) {
    let (studio, cx, _folder, path, theirs) = opened(app, Locale::En, size(px(1320.), px(820.)));
    refuse(cx, &path, &theirs);
    let controls = |s: &Studio| {
        let conflict = s.disk_conflict.as_ref().unwrap();
        (conflict.save_as.clone(), conflict.reload.clone())
    };
    let (save_as, reload) = studio.read_with(cx, |s, _| controls(s));
    cx.update(|w, app| w.focus(&reload, app));
    frame(cx);
    cx.simulate_keystrokes("ctrl-s");
    frame(cx);
    cx.update(|w, app| {
        assert!(controls(studio.read(app)).1 == reload);
        assert!(reload.is_focused(w) && reload.is_rendered(w));
    });
    // The file goes away, and Reload with it.
    std::fs::remove_file(&path).unwrap();
    cx.simulate_keystrokes("ctrl-s");
    frame(cx);
    assert!(cx.debug_bounds("disk-conflict-reload").is_none());
    cx.update(|w, _| assert!(save_as.is_focused(w) && save_as.is_rendered(w)));
}

#[gpui::test]
fn a_file_in_place_ends_the_conflict_even_when_its_durability_is_uncertain(
    app: &mut TestAppContext,
) {
    let (studio, cx, _folder, path, theirs) = opened(app, Locale::En, size(px(1320.), px(820.)));
    refuse(cx, &path, &theirs);
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.disk_conflict.as_ref().unwrap().save_as.clone(), c);
        let result = Err(WorkflowError::VisibleDurabilityUncertain(
            std::io::Error::other("sync"),
        ));
        s.report_save_then(&result, None, w, c);
    });
    frame(cx);
    assert!(cx.debug_bounds("disk-conflict").is_none());
    cx.update(|w, app| {
        let s = studio.read(app);
        assert!(s.error && s.disk_conflict_state().is_none());
        assert!(s.focus.is_focused(w));
    });
}

#[gpui::test]
fn a_run_visit_keeps_its_frame_and_the_choices_return_after_it(app: &mut TestAppContext) {
    for viewport in [size(px(1320.), px(820.)), size(px(640.), px(480.))] {
        let (studio, cx, _folder, path, theirs) = opened(app, Locale::En, viewport);
        let run = |cx: &mut VisualTestContext| {
            studio.update_in(cx, |s, w, c| {
                s.open_in_memory(None, w, c);
                assert!(s.in_memory.is_some());
            });
            frame(cx);
            let bounds = ["designer-scroll", "runtime-v1-run-dock"]
                .map(|part| cx.debug_bounds(part).unwrap());
            let bar = cx.debug_bounds("disk-conflict").is_some();
            studio.update_in(cx, |s, w, c| {
                s.in_memory = None;
                w.focus(&s.focus, c);
                c.notify();
            });
            frame(cx);
            (bounds, bar)
        };
        let clean = run(cx);
        refuse(cx, &path, &theirs);
        assert!(cx.debug_bounds("disk-conflict").is_some());
        assert_eq!(run(cx), clean, "{viewport:?}");
        assert!(cx.debug_bounds("disk-conflict").is_some());
    }
}

#[gpui::test]
fn the_solved_canvas_is_where_it_is_painted_under_the_bar(app: &mut TestAppContext) {
    let (studio, cx, _folder, path, theirs) = opened(app, Locale::En, size(px(1320.), px(820.)));
    let painted_as_solved = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let s = studio.read(app);
            let shell = s.measure_shell(w, app.text_scale_factor(), &s.document_status());
            assert_eq!(
                s.scroll.bounds().top(),
                px(shell.layout.canvas.y as f32 + shell.designer_header())
            );
        });
    };
    painted_as_solved(cx);
    refuse(cx, &path, &theirs);
    painted_as_solved(cx);
}

#[gpui::test]
fn reactivation_checks_source_without_reloading_or_writing(app: &mut TestAppContext) {
    for (locale, dark, width, height) in crate::ui::dialog::test_viewports() {
        let (studio, cx, _dir, path, theirs) = opened(app, locale, size(px(width), px(height)));
        studio.update(cx, |s, c| s.apply_theme(dark, c));
        edit(&studio, cx);
        let mine = bytes(&studio, cx);
        let original = std::fs::read(&path).unwrap();
        for state in [Some(&original), Some(&theirs), None, Some(&original)] {
            cx.deactivate_window();
            match state {
                Some(data) => std::fs::write(&path, data).unwrap(),
                None => std::fs::remove_file(&path).unwrap(),
            }
            cx.update(|w, _| w.activate_window());
            frame(cx);
            assert_eq!(bytes(&studio, cx), mine);
            assert_eq!(std::fs::read(&path).ok().as_ref(), state);
            assert_eq!(
                cx.debug_bounds("disk-conflict").is_some(),
                state != Some(&original)
            );
            assert_eq!(
                cx.debug_bounds("disk-conflict-reload").is_some(),
                state == Some(&theirs)
            );
            if state == Some(&theirs) {
                studio.update_in(cx, |s, w, c| {
                    w.focus(&s.open_disk_conflict().unwrap().reload, c)
                });
                cx.simulate_keystrokes("enter");
                frame(cx);
                assert!(cx.has_pending_prompt());
                let cancel = studio.read_with(cx, |s, _| s.locale.label(Msg::Cancel));
                cx.simulate_prompt_answer(cancel);
                frame(cx);
            }
        }
    }
}

#[gpui::test]
fn read_only_keyboard_copies_original_and_retries_the_source(app: &mut TestAppContext) {
    let future = include_bytes!("../../crates/lensweft-editor/tests/fixtures/future.lwflow");
    for (locale, dark, width, height) in crate::ui::dialog::test_viewports() {
        let (studio, cx, dir, path, repaired) = opened(app, locale, size(px(width), px(height)));
        std::fs::write(&path, future).unwrap();
        studio.update_in(cx, |s, w, c| {
            s.apply_theme(dark, c);
            s.load_file(path.clone(), w, c);
        });
        frame(cx);
        for id in [
            "readonly-copy",
            "readonly-retry",
            "readonly-location",
            "readonly-open-another",
        ] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert!(bounds.right() <= px(width) && bounds.bottom() <= px(height));
        }
        let copy = dir.path().join("copy.lwflow");
        std::fs::write(&path, &repaired).unwrap();
        for destination in [&path, &copy] {
            studio.update_in(cx, |s, w, c| w.focus(&s.read_only_controls[0], c));
            cx.simulate_keystrokes("enter");
            assert!(cx.did_prompt_for_new_path());
            cx.simulate_new_path_selection(|_| Some(destination.clone()));
            frame(cx);
            assert_eq!(std::fs::read(&path).unwrap(), repaired);
            assert!(studio.read_with(cx, |s, _| s.document.editable().is_none()));
        }
        assert_eq!(std::fs::read(copy).unwrap(), future);
        cx.simulate_keystrokes("tab");
        cx.update(|w, c| assert!(studio.read(c).read_only_controls[1].is_focused(w)));
        cx.simulate_keystrokes("enter");
        frame(cx);
        assert_eq!(bytes(&studio, cx), repaired);
    }
}

#[gpui::test]
fn delayed_activation_read_cannot_follow_save_as_or_document_replacement(app: &mut TestAppContext) {
    let (studio, cx, dir, path, theirs) = opened(app, Locale::En, size(px(640.), px(430.)));
    let copy = dir.path().join("mine.lwflow");
    std::fs::write(&path, &theirs).unwrap();
    studio.update_in(cx, |s, w, c| {
        // Start the read before publishing. The UI callback cannot run until
        // this update returns, even if the worker has already read the file.
        s.check_disk(w, c);
        let result = s.document.editable_mut().unwrap().save_as(&copy);
        assert!(result.is_ok());
        s.report_save_then(&result, None, w, c);
    });
    frame(cx);
    assert!(cx.debug_bounds("disk-conflict").is_none());
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    std::fs::remove_file(&copy).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.check_disk(w, c);
        s.load_file(path.clone(), w, c);
    });
    frame(cx);
    assert!(cx.debug_bounds("disk-conflict").is_none());
    assert_eq!(bytes(&studio, cx), theirs);
}
