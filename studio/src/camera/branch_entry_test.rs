use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

fn choose(test: &mut VisualTestContext, label: &str) {
    test.simulate_keystrokes("ctrl-k");
    test.simulate_input(label);
    draw(test);
}

fn mount(
    app: &mut TestAppContext,
    locale: Locale,
    width: f32,
    height: f32,
) -> (Entity<Studio>, &mut VisualTestContext) {
    let id = |value: &str| Id::new(value).unwrap();
    let action = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Same branch label".into(),
        },
    };
    let doc = WorkflowDocument::new(
        id("authored-first-child"),
        0,
        vec![
            Node::If {
                id: id("actual-if"),
                condition: true,
                then_body: (0..24).map(|i| action(&format!("then-{i:02}"))).collect(),
                else_body: vec![action("else-first"), action("else-second")],
            },
            Node::If {
                id: id("empty-else"),
                condition: false,
                then_body: vec![action("only-then")],
                else_body: vec![],
            },
        ],
    )
    .unwrap();
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(width), px(height)));
    studio.update_in(test, |s, w, c| {
        let draft = Draft::new(WorkflowDraft::new(
            "Separate authored arms",
            EditorSession::new(doc),
        ));
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
        w.activate_window();
    });
    test.simulate_keystrokes("alt-2 home right");
    draw(test);
    (studio, test)
}

#[gpui::test]
fn search_enters_exact_then_or_else_without_supposing_conditions_or_editing(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });

    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 780.)] {
        let (studio, test) = mount(cx, locale, width, height);
        let (wire, history) = test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "then-00");
            assert!(
                s.canvas_controls.borrow()["node-then-00"]
                    .focus
                    .is_focused(w)
            );
            (
                draft.portable_test_wire().unwrap(),
                draft.editor().history_state(),
            )
        });
        test.simulate_keystrokes("left");
        choose(
            test,
            if locale == Locale::Vi {
                "Đến bước đầu nhánh Nếu sai"
            } else {
                "Go to first Else step"
            },
        );
        assert!(test.debug_bounds("command-active").is_some());
        test.simulate_keystrokes("enter");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let card = &controls["node-else-first"];
            assert!(s.palette.is_none() && card.focus.is_focused(w));
            assert!(
                s.flow_bounds()
                    .unwrap()
                    .contains(&card.bounds.get().center())
            );
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "else-first");
            assert_eq!(draft.portable_test_wire().unwrap(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
        // Do the inverse via the independently explicit command; existing
        // implicit Right in setup still follows structural order.
        test.simulate_keystrokes("left");
        choose(
            test,
            if locale == Locale::Vi {
                "Đến bước đầu nhánh Nếu đúng"
            } else {
                "Go to first Then step"
            },
        );
        test.simulate_keystrokes("enter");
        draw(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "then-00");
            assert!(
                s.canvas_controls.borrow()["node-then-00"]
                    .focus
                    .is_focused(w)
            );
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
        });
    }
}

#[gpui::test]
fn branch_search_has_no_empty_arm_fallback_and_refuses_retired_if(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = mount(cx, Locale::En, 1320., 780.);
    test.simulate_keystrokes("left");
    choose(test, "Go to first Else step");
    assert!(test.debug_bounds("command-active").is_some());
    studio.update_in(test, |s, _, c| {
        // Same workflow and revision; model an If selection replacement
        // after the existing Palette captured its exact source card.
        s.document.editable_mut().unwrap().selected = Some(Id::new("empty-else").unwrap());
        c.notify();
    });
    draw(test);
    assert!(test.debug_bounds("command-empty").is_some());
    test.simulate_keystrokes("enter escape");
    draw(test);

    test.simulate_keystrokes("end left");
    choose(test, "Go to first Else step");
    assert!(test.debug_bounds("command-empty").is_some());
    test.simulate_keystrokes("enter escape");
    draw(test);
    test.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert!(s.palette.is_none());
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "empty-else");
        assert!(
            s.canvas_controls.borrow()["node-empty-else"]
                .focus
                .is_focused(w)
        );
        assert_eq!(d.editor().undo_depth(), 0);
    });
}
