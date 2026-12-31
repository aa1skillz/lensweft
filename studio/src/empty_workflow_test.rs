use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, app| {
        w.refresh();
        w.draw(app).clear(app);
    });
}

#[gpui::test]
fn an_empty_canvas_offers_the_first_step_until_there_is_one(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, viewport, view) in [
        (Locale::En, size(px(1320.), px(820.)), View::Flowchart),
        (Locale::Vi, size(px(640.), px(430.)), View::Flowchart),
        (Locale::Vi, size(px(640.), px(430.)), View::Steps),
    ] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(viewport);
        let mut wire: serde_json::Value =
            serde_json::from_slice(&Draft::sample().workflow_bytes()).unwrap();
        wire["body"] = serde_json::json!([]);
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable");
        };
        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(flow);
            draft.view = view;
            s.locale = locale;
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.activate_window();
        });
        frame(cx);
        let hint = cx.debug_bounds("empty-workflow").unwrap();
        assert!(hint.left() >= px(0.) && hint.right() <= viewport.width);
        if view == View::Flowchart {
            let bar = cx.debug_bounds("designer-camera-strip").unwrap();
            // Beside the controls where they stand, above them where they lie.
            assert!(!hint.intersects(&bar), "{hint:?} over {bar:?}");
        }
        // A file first, in its own form. Escape goes back and adds nothing.
        for id in ["csv.read", crate::catalog::EXCEL_READ_FILE_ID] {
            let start = cx
                .debug_bounds(match id {
                    "csv.read" => "empty-workflow-csv.read",
                    _ => "empty-workflow-excel.read_file",
                })
                .expect(id);
            assert!(hint.contains(&start.center()));
            cx.simulate_click(start.center(), Default::default());
            frame(cx);
            studio.read_with(cx, |s, _| {
                let picker = s.picker.as_ref().expect("its form");
                let form =
                    matches!(picker.phase, Phase::Bindings(_)) || picker.table_form.is_some();
                assert!(form, "{id}");
                assert!(picker.target.ends_workflow());
            });
            // The card of the first step stands where the words were.
            assert!(cx.debug_bounds("empty-workflow").is_none());
            cx.simulate_keystrokes("escape");
            frame(cx);
        }
        let before = studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().editor().undo_depth()
        });
        let add = cx.debug_bounds("empty-workflow-add").unwrap();
        cx.simulate_click(add.center(), Default::default());
        frame(cx);
        assert!(studio.read_with(cx, |s, _| s.picker.is_some()));
        cx.simulate_keystrokes("escape");
        frame(cx);
        assert!(cx.debug_bounds("empty-workflow").is_some());
        studio.update(cx, |s, c| {
            let draft = s.document.editable_mut().unwrap();
            assert_eq!(draft.editor().undo_depth(), before);
            let target = draft.target_after_selection();
            draft.insert(&target, &LOG, "first").unwrap();
            c.notify();
        });
        frame(cx);
        assert!(cx.debug_bounds("empty-workflow").is_none());
    }
}
