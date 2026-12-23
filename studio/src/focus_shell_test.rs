//! Mounted responsive Focus row and its existing Workspace return.
use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
}

fn status_visible(window: &Window, locale: Locale) -> bool {
    let tree: serde_json::Value =
        serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
    tree["nodes"].as_object().unwrap().values().any(|node| {
        node["aria"]["role"] == "Status"
            && node["aria"]["label"]
                .as_str()
                .is_some_and(|label| label.contains(locale.label(Msg::DevelopmentBuild)))
    })
}

#[gpui::test]
fn compact_focus_keeps_exit_and_check_targets_inside_and_restores_docked_workspace(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, dark) in [(Locale::Vi, true), (Locale::En, false)] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(800.)));
        test.simulate_accessibility_activation();
        let (workbench, identity, wire, selection) = studio.update_in(test, |s, w, c| {
            let d = s.document.editable().unwrap();
            let initial = (
                s.workbench.clone(),
                s.document_session.clone(),
                d.workflow_bytes(),
                d.selected.clone(),
            );
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            c.notify();
            initial
        });
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let layout = s.measure_shell(w, c.text_scale_factor(), "").layout;
            assert_eq!(layout.panel(Side::Left).mode, Mode::Docked);
            assert_eq!(layout.panel(Side::Right).mode, Mode::Docked);
            assert!(status_visible(w, locale));
            assert!(s.focus_trigger.is_rendered(w));
            w.focus(&s.focus_trigger.clone(), c);
        });
        test.simulate_keystrokes("enter");
        draw(test);
        test.simulate_resize(size(px(352.), px(320.)));
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.workbench.focus && s.workbench.drawer.is_none());
            assert!(s.focus_trigger.is_rendered(w));
            assert!(!status_visible(w, locale));
        });

        let check = test
            .debug_bounds("draft.test")
            .expect("actual Check Draft control");
        let bar = test
            .debug_bounds("designer-toolbar")
            .expect("actual Focus toolbar");
        eprintln!("A97 Focus {locale:?}: toolbar={bar:?} check={check:?}");
        assert!(
            check.right() <= bar.right() - px(12.),
            "A97_INTENDED_STOCK_RED: compact Focus chrome clips the existing Check Draft control"
        );
        let exit = test
            .debug_bounds("view.focus")
            .expect("actual Exit Focus control");
        let titlebar = test.debug_bounds("studio-document-titlebar").unwrap();
        assert!(titlebar.contains(&exit.center()) && !bar.contains(&exit.center()));
        assert!(exit.right() <= titlebar.right() && exit.size.width == px(34.));
        test.update(|w, c| {
            let s = studio.read(c);
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = s
                .locale
                .label(Msg::Source("Exit Focus Mode", "Thoát chế độ tập trung"));
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|node| node["aria"]["role"] == "Button" && node["aria"]["label"] == label)
            );
            assert_eq!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .filter(
                        |node| node["aria"]["role"] == "Button" && node["aria"]["label"] == label
                    )
                    .count(),
                1
            );
        });
        test.simulate_keystrokes("ctrl-alt-b");
        draw(test);
        assert!(studio.read_with(test, |s, _| s.workbench.drawer == Some(Side::Right)));
        test.simulate_keystrokes("escape");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.workbench.focus && s.workbench.drawer.is_none());
            assert!(s.focus_trigger.is_focused(w));
        });
        let exit_now = test.debug_bounds("view.focus").unwrap();
        assert_eq!(exit_now, exit);
        test.simulate_click(exit_now.center(), Default::default());
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.focus_trigger.is_rendered(w) && s.focus_trigger.is_focused(w));
            assert!(
                status_visible(w, locale),
                "the original Status belongs to the restored Workspace"
            );
            assert_eq!(s.workbench, workbench);
        });
        test.simulate_resize(size(px(1440.), px(800.)));
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let layout = s.measure_shell(w, c.text_scale_factor(), "").layout;
            assert_eq!(layout.panel(Side::Left).mode, Mode::Docked);
            assert_eq!(layout.panel(Side::Right).mode, Mode::Docked);
            assert!(s.focus_trigger.is_focused(w) && status_visible(w, locale));
            assert!(Rc::ptr_eq(&s.document_session, &identity));
            assert_eq!(d.workflow_bytes(), wire);
            assert_eq!(d.selected, selection);
            assert!(!d.editor().can_undo());
        });
        test.simulate_keystrokes("ctrl-alt-f");
        draw(test);
        assert!(studio.read_with(test, |s, _| s.workbench.focus));
        test.simulate_keystrokes("ctrl-alt-f");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(!s.workbench.focus && s.focus_trigger.is_focused(w));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), wire);
        });
    }
}

#[gpui::test]
fn r4_title_focus_caption_wide_and_single_accessible_compact_control(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            c.notify();
        });
        draw(test);
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                d.selected.clone(),
                s.workbench.prefs,
            )
        });
        let titlebar = test.debug_bounds("studio-document-titlebar").unwrap();
        let tab = test.debug_bounds("active-document").unwrap();
        let focus = test.debug_bounds("view.focus").unwrap();
        let label = test
            .debug_bounds("studio-title-focus-label")
            .expect("actual visible wide Focus label");
        assert!(focus.size.height >= px(28.) && focus.size.width > px(34.));
        assert!(focus.contains(&label.center()) && titlebar.contains(&focus.center()));
        assert!(label.right() <= focus.right() && tab.right() <= focus.left());
        test.update(|w, c| {
            let s = studio.read(c);
            let shell = s.measure_shell(w, c.text_scale_factor(), "");
            assert!(shell.title_focus_label);
            assert_eq!(focus.size.width, px(shell.title_focus_width));
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(tree.contains(s.locale.label(Msg::Focus)));
        });
        test.simulate_click(focus.center(), Default::default());
        draw(test);
        let active = test.debug_bounds("view.focus").unwrap();
        let active_label = test.debug_bounds("studio-title-focus-label").unwrap();
        assert_eq!(focus.size.width, active.size.width);
        assert!(active.contains(&active_label.center()));
        assert!(studio.read_with(test, |s, _| s.workbench.focus));
        // Exit via the incumbent shortcut, preserving same single title control.
        test.simulate_keystrokes("ctrl-alt-f");
        draw(test);
        assert!(!studio.read_with(test, |s, _| s.workbench.focus));
        test.simulate_resize(size(px(352.), px(320.)));
        draw(test);
        let compact_focus = test.debug_bounds("view.focus").unwrap();
        let compact_title = test.debug_bounds("studio-document-titlebar").unwrap();
        let compact_tab = test.debug_bounds("active-document").unwrap();
        assert_eq!(compact_focus.size.width, px(34.));
        assert!(
            compact_focus.size.height >= px(28.) && compact_title.contains(&compact_focus.center())
        );
        assert!(compact_tab.right() <= compact_focus.left() && compact_tab.size.width >= px(44.));
        assert!(test.debug_bounds("studio-title-focus-label").is_none());
        test.update(|w, c| {
            let s = studio.read(c);
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let name = s.locale.label(Msg::Focus);
            let actual = tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter(|node| node["aria"]["role"] == "Button" && node["aria"]["label"] == name)
                .count();
            assert_eq!(actual, 1);
            assert!(s.focus_trigger.is_rendered(w));
            let d = s.document.editable().unwrap();
            assert_eq!(
                (
                    d.workflow_bytes(),
                    d.editor().history_state(),
                    d.selected.clone(),
                    s.workbench.prefs
                ),
                before
            );
        });
    }
}
