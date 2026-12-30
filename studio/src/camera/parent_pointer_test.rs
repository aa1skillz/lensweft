use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| w.draw(c).clear(c));
}

fn mount_pointer_branch(
    app: &mut TestAppContext,
    locale: Locale,
) -> (Entity<Studio>, &mut VisualTestContext) {
    let id = |name: &str| Id::new(name).unwrap();
    let action = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Identical authored label".into(),
        },
    };
    let doc = WorkflowDocument::new(
        id("pointer-if-round-trip"),
        0,
        vec![Node::If {
            id: id("outer"),
            condition: true,
            then_body: vec![Node::If {
                id: id("inner"),
                condition: false,
                then_body: vec![action("then-first")],
                else_body: vec![action("else-first"), action("actual-else")],
            }],
            else_body: vec![action("outer-else")],
        }],
    )
    .unwrap();
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1500.), px(800.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        let draft = Draft::new(WorkflowDraft::new(
            "Nested controlling If",
            EditorSession::new(doc),
        ));
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
        w.activate_window();
    });
    cx.simulate_keystrokes("alt-1 home right right down down");
    draw(cx);
    (studio, cx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str, expectation: &str) {
    let target = cx.debug_bounds(selector).expect(expectation);
    cx.simulate_click(target.center(), Default::default());
    draw(cx);
}

fn exact_focus(studio: &Entity<Studio>, cx: &mut VisualTestContext, id: &str) {
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        let items = s.canvas_controls.borrow();
        let row = &items[&format!("node-{id}")];
        assert_eq!(d.selected.as_ref().unwrap().as_str(), id);
        assert!(row.focus.is_focused(w) && row.focus.is_rendered(w));
        assert!(
            s.flow_bounds()
                .unwrap()
                .contains(&row.bounds.get().center())
        );
    });
}

#[gpui::test]
fn camera_footer_pointer_can_return_through_both_exact_authored_ancestors(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = mount_pointer_branch(app, locale);
        exact_focus(&studio, cx, "actual-else");
        let (wire, history, camera) = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                s.camera,
            )
        });
        let budget = cx.debug_bounds("view.flow-parent-if").unwrap().size.width;
        click(cx, "view.flow-parent-if", "existing leaf Go to If");
        exact_focus(&studio, cx, "inner");
        click(
            cx,
            "view.flow-parent-if",
            "existing inner Go to If still reachable",
        );
        exact_focus(&studio, cx, "outer");
        assert!(cx.debug_bounds("view.flow-parent-if").is_none());
        let return_only = cx
            .debug_bounds("view.flow-branch-return")
            .expect("the outer If must expose the exact authored pointer Return");
        assert!(return_only.size.width <= budget);
        cx.update(|w, _| {
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = crate::studio::palette::Command::ReturnBranchCaller.label(locale);
            assert!(
                tree["nodes"].as_object().unwrap().values().any(|row| {
                    row["aria"]["role"] == "Button" && row["aria"]["label"] == label
                })
            );
        });
        click(cx, "view.flow-branch-return", "return to exact inner If");
        exact_focus(&studio, cx, "inner");
        let a = cx.debug_bounds("view.flow-parent-if").unwrap();
        let b = cx.debug_bounds("view.flow-branch-return").unwrap();
        // One after the other, each as wide as every other button there.
        assert!(a.right() <= b.left());
        assert!(a.size.width <= budget && b.size.width <= budget);
        click(
            cx,
            "view.flow-branch-return",
            "return to exact original Else",
        );
        exact_focus(&studio, cx, "actual-else");
        assert!(cx.debug_bounds("view.flow-branch-return").is_none());
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(s.camera == camera);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });

        cx.simulate_resize(size(px(352.), px(320.)));
        draw(cx);
        // The smallest window has them too, with every other button beside them.
        let bar = cx.debug_bounds("camera-footer").unwrap();
        for name in ["view.flow-parent-if", "zoom-in"] {
            let button = cx.debug_bounds(name).unwrap();
            assert_eq!(bar.intersect(&button), button, "{name}");
        }
        assert!(bar.left() >= px(0.) && bar.right() <= px(352.));
        cx.simulate_keystrokes("left");
        draw(cx);
        exact_focus(&studio, cx, "inner");
        assert!(cx.debug_bounds("view.flow-branch-return").is_some());
        cx.simulate_keystrokes("alt-right");
        draw(cx);
        exact_focus(&studio, cx, "actual-else");
    }
}

#[gpui::test]
fn camera_footer_held_return_cannot_activate_a_new_ancestor_receipt(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = mount_pointer_branch(app, Locale::En);
    exact_focus(&studio, cx, "actual-else");
    click(cx, "view.flow-parent-if", "existing leaf Go to If");
    exact_focus(&studio, cx, "inner");
    let held = cx
        .debug_bounds("view.flow-branch-return")
        .expect("the inner If must expose a separate exact pointer Return");
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: held.center(),
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    });
    // Pointer-down did not steal the card's focus. A genuine parent key
    // retires the held paint and creates a different return destination.
    cx.simulate_keystrokes("left");
    draw(cx);
    exact_focus(&studio, cx, "outer");
    let fresh = cx.debug_bounds("view.flow-branch-return").unwrap();
    assert!(fresh.contains(&held.center()));
    cx.simulate_event(gpui::MouseUpEvent {
        button: MouseButton::Left,
        position: held.center(),
        modifiers: Default::default(),
        click_count: 1,
    });
    draw(cx);
    exact_focus(&studio, cx, "outer");

    click(cx, "view.flow-branch-return", "new deliberate Return works");
    exact_focus(&studio, cx, "inner");
}
