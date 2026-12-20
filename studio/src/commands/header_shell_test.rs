//! Artificial platform text-scale observation; the title bar itself is Studio.
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
}

#[gpui::test]
fn large_text_keeps_compact_document_title_and_menu_routes(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
        c.set_global(StudioHeaderTestScale(2.25));
    });
    for (locale, dark, name) in [
        (
            Locale::Vi,
            true,
            "Đối soát hóa đơn tháng mười hai — bàn giao chi nhánh",
        ),
        (
            Locale::En,
            false,
            "Reconcile regional invoices before handoff",
        ),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(352.), px(320.)));
        test.simulate_accessibility_activation();
        let (wire, ax_title) = studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            let doc =
                WorkflowDocument::new(Id::new("large-header-test").unwrap(), 0, vec![]).unwrap();
            let draft = Draft::from_template(WorkflowDraft::new(name, EditorSession::new(doc)));
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
            w.focus(&s.file_trigger, c);
            c.notify();
            (
                s.document.editable().unwrap().workflow_bytes(),
                s.document_label(),
            )
        });
        draw(test);
        let title = test.debug_bounds("active-document-title");
        let tab = test.debug_bounds("active-document");
        let dirty = test.debug_bounds("active-document-dirty");
        eprintln!("MAIN_WORKSPACE_2.25 {locale:?} tab={tab:?} title={title:?} dirty={dirty:?}");
        assert!(
            title.is_some_and(|r| r.size.width >= px(44.))
                && dirty
                    .zip(tab)
                    .is_some_and(|(dot, tab)| dot.right() <= tab.right() - px(8.)),
            "MW_HEADER_INTENDED_STOCK_RED: scaled menu row left no usable title/dirty reserve"
        );
        let (title, tab, dirty) = (title.unwrap(), tab.unwrap(), dirty.unwrap());
        assert!(tab.right() <= px(352.) && title.right() <= dirty.left());
        let file = test.debug_bounds("file-trigger").unwrap();
        let view = test.debug_bounds("view-trigger").unwrap();
        assert_eq!(file.size.width, px(36.));
        assert_eq!(view.size.width, px(36.));
        assert!(file.right() <= view.left() && view.right() < tab.left());
        test.update(|w, c| {
            let s = studio.read(c);
            assert!(s.file_trigger.is_focused(w) && w.is_window_active());
            let ax: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = ax["nodes"].as_object().unwrap();
            for name in [s.locale.label(Msg::File), s.locale.label(Msg::View)] {
                assert!(
                    nodes
                        .values()
                        .any(|node| node["aria"]["role"] == "Button"
                            && node["aria"]["label"] == name),
                    "{locale:?}: icon mode must keep the real accessible menu name"
                );
            }
            assert!(
                nodes.values().any(|node| node["aria"]["role"] == "Tab"
                    && node["aria"]["label"] == ax_title.as_str())
            );
        });

        test.simulate_click(file.center(), Default::default());
        draw(test);
        assert!(studio.read_with(test, |s, _| s.menu == Some(Menu::File)));
        test.simulate_keystrokes("escape");
        draw(test);
        test.update(|w, c| assert!(studio.read(c).file_trigger.is_focused(w)));
        test.simulate_click(view.center(), Default::default());
        draw(test);
        assert!(studio.read_with(test, |s, _| s.menu == Some(Menu::View)));
        test.simulate_keystrokes("escape");
        draw(test);
        test.update(|w, c| assert!(studio.read(c).view_trigger.is_focused(w)));
        test.simulate_keystrokes("ctrl-k");
        draw(test);
        assert!(studio.read_with(test, |s, _| s.palette.is_some()));
        test.simulate_keystrokes("escape");
        draw(test);
        test.update(|w, c| assert!(studio.read(c).view_trigger.is_focused(w)));

        test.simulate_resize(size(px(1280.), px(720.)));
        draw(test);
        assert!(test.debug_bounds("file-trigger").unwrap().size.width > px(36.));
        assert!(test.debug_bounds("view-trigger").unwrap().size.width > px(36.));
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.view_trigger.is_focused(w));
            assert!(s.palette.is_none() && s.menu.is_none());
            assert_eq!(d.workflow_bytes(), wire);
            assert!(d.is_dirty());
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}
