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
        assert!(exit.left() >= bar.left() + px(12.) && exit.right() <= check.left());
        assert!(bar.contains(&exit.center()) && exit.size.width == px(34.));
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
            w.focus(&s.properties_trigger.clone(), c);
        });
        test.simulate_keystrokes("enter");
        draw(test);
        assert!(studio.read_with(test, |s, _| s.workbench.drawer == Some(Side::Right)));
        test.simulate_keystrokes("escape");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.workbench.focus && s.workbench.drawer.is_none());
            assert!(s.properties_trigger.is_focused(w));
        });
        let exit_now = test.debug_bounds("view.focus").unwrap();
        assert_eq!(exit_now, exit);
        test.simulate_click(exit_now.center(), Default::default());
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.view_trigger.is_focused(w) && s.view_trigger.is_rendered(w));
            assert!(!s.focus_trigger.is_rendered(w));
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
            assert!(s.view_trigger.is_focused(w) && status_visible(w, locale));
            assert!(Rc::ptr_eq(&s.document_session, &identity));
            assert_eq!(d.workflow_bytes(), wire);
            assert_eq!(d.selected, selection);
            assert!(!d.editor().can_undo());
        });
    }
}
