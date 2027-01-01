use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::Value;

const PATH_REASON: &str = "Nhập đường dẫn tệp.";

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    test.simulate_resize(size(px(352.), px(490.)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, app| {
        s.locale = Locale::Vi;
        s.apply_theme(true, app);
        w.focus(&s.focus, app);
        w.activate_window();
    });
    (studio, test)
}

fn settle(test: &mut VisualTestContext) {
    for _ in 0..2 {
        test.run_until_parked();
        test.update(|w, app| {
            w.simulate_next_frame(app);
            w.refresh();
            w.draw(app).clear(app);
        });
    }
}

fn snapshot(s: &Studio, _: &App) -> (Vec<u8>, usize, Option<Id>) {
    let d = s.document.editable().unwrap();
    (
        d.workflow_bytes(),
        d.editor().undo_depth(),
        d.selected.clone(),
    )
}

fn open(test: &mut VisualTestContext) {
    test.simulate_keystrokes("a e x i s t s enter");
    settle(test);
    assert!(test.debug_bounds("configuration-refusal-0").is_none());
    assert!(test.debug_bounds("configuration-refusal-1").is_none());
}

fn assert_inline(test: &mut VisualTestContext, index: usize, expected: &str) {
    let selector = match index {
        0 => "configuration-refusal-reason-0",
        1 => "configuration-refusal-reason-1",
        _ => panic!("only exact Path and Boolean Destination are exercised"),
    };
    let bounds = test
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("FILE_EXISTS_INLINE_CANONICAL_REASON_MISSING: {selector}"));
    let form = test.debug_bounds("insert-picker").unwrap();
    assert!(
        form.contains(&bounds.center()),
        "inline reason must be inside the revealed form"
    );
    test.update(|w, _| {
        let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        assert!(
            tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .any(|node| node["aria"]["label"].as_str() == Some(expected))
        );
    });
}

fn click(test: &mut VisualTestContext, selector: &'static str) {
    let bounds = test.debug_bounds(selector).expect("rendered form control");
    assert!(
        test.debug_bounds("insert-picker")
            .unwrap()
            .contains(&bounds.center())
    );
    test.simulate_click(bounds.center(), gpui::Modifiers::default());
    settle(test);
}

#[gpui::test]
fn configuration_refusals_follow_exact_file_input_and_output(cx: &mut TestAppContext) {
    let (studio, test) = setup(cx);
    let before = studio.read_with(test, snapshot);
    assert_eq!(before.2.as_ref().map(Id::as_str), Some("intake"));
    open(test);
    test.simulate_keystrokes("enter");
    settle(test);
    test.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("File Exists form stays mounted");
        };
        assert_eq!((form.entry.id, form.entry.version), ("file.exists", 1));
        assert_eq!(picker.error, Some(PATH_REASON));
        assert!(
            form.rows[0]
                .literal()
                .unwrap()
                .focus_handle(app)
                .is_focused(w)
        );
    });
    assert_eq!(studio.read_with(test, snapshot), before);
    assert_inline(test, 0, PATH_REASON);
    assert!(test.debug_bounds("configuration-refusal-1").is_none());

    test.simulate_keystrokes("x");
    settle(test);
    assert!(test.debug_bounds("configuration-refusal-0").is_none());
    // Reflow receives the updated draft without another Apply gesture.
    test.simulate_resize(size(px(960.), px(640.)));
    settle(test);
    studio.read_with(test, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            None,
            "CORRECTED_TYPED_FIELD_RETAINED_STALE_FOOTER_ALERT"
        );
    });
    assert_eq!(studio.read_with(test, snapshot), before);
    test.simulate_resize(size(px(352.), px(490.)));
    settle(test);
    test.simulate_keystrokes("enter");
    settle(test);
    let output_instruction = test.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("destination refusal must stay in the form");
        };
        assert!(form.rows[1].focus.is_focused(w));
        picker
            .error
            .expect("the existing canonical destination refusal")
    });
    assert_inline(test, 1, output_instruction);
    assert!(test.debug_bounds("configuration-refusal-0").is_none());
    assert_eq!(studio.read_with(test, snapshot), before);
    test.simulate_keystrokes("space");
    settle(test);
    assert!(test.debug_bounds("configuration-refusal-1").is_none());
    assert_eq!(studio.read_with(test, snapshot), before);

    click(test, "commit-insert");
    studio.read_with(test, |s, app| {
        assert!(s.no_open_form());
        assert_eq!(snapshot(s, app).1, before.1 + 1);
        let d = s.document.editable().unwrap();
        let Some(Node::Action {
            action: action @ Action::Catalog(node),
            ..
        }) = d.selected_node()
        else {
            panic!("only the actual Add commits File Exists");
        };
        assert_eq!((action.id(), action.version()), ("file.exists", 1));
        assert_eq!(node.bindings().inputs["path"], Input::FilePath("x".into()));
        assert_eq!(node.bindings().outputs["exists"].as_str(), "file_exists");
    });
    test.simulate_keystrokes("ctrl-z");
    settle(test);
    let (after, depth, selected) = studio.read_with(test, snapshot);
    let actual: Value = serde_json::from_slice(&after).unwrap();
    let mut expected: Value = serde_json::from_slice(&before.0).unwrap();
    assert_ne!(actual["revision"], expected["revision"]);
    expected["revision"] = actual["revision"].clone();
    assert_eq!(actual, expected);
    assert_eq!(depth, before.1);
    assert!(
        selected.is_none(),
        "Undo of an ordinary insertion clears the selection of the removed node"
    );
}

#[gpui::test]
fn configuration_refusal_retires_on_repair_revision_and_equal_wire_visit(cx: &mut TestAppContext) {
    let (studio, test) = setup(cx);
    for replace_document in [false, true] {
        open(test);
        test.simulate_keystrokes("enter");
        settle(test);
        assert_inline(test, 0, PATH_REASON);
        test.simulate_keystrokes("x");
        settle(test);
        assert!(test.debug_bounds("configuration-refusal-0").is_none());
        test.simulate_keystrokes("ctrl-a backspace");
        settle(test);
        assert!(
            test.debug_bounds("configuration-refusal-0").is_none(),
            "typing back to an invalid value may not resurrect the old refusal"
        );
        test.simulate_keystrokes("enter");
        settle(test);
        assert_inline(test, 0, PATH_REASON);

        let before = studio.read_with(test, snapshot);
        let visit = studio.read_with(test, |s, _| s.picker.as_ref().unwrap().cancel.clone());
        // Controlled invalidation of an extant form uses real Editor/session
        // transitions; no new stale event handler or filesystem fixture.
        studio.update_in(test, |s, w, app| {
            if replace_document {
                let OpenedWorkflow::Editable(workflow) = decode(&before.0).unwrap() else {
                    panic!("the same canonical wire stays editable");
                };
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "Synthetic equal-wire replacement",
                    w,
                    app,
                );
            } else {
                let d = s.document.editable_mut().unwrap();
                d.insert(
                    &d.target_after_selection(),
                    &LOG,
                    "synthetic revision change",
                )
                .unwrap();
                d.undo().unwrap();
                app.notify();
            }
        });
        settle(test);
        let current = studio.read_with(test, snapshot);
        if replace_document {
            assert_eq!(current.0, before.0);
        } else {
            assert_ne!(current.0, before.0);
        }
        studio.read_with(test, |s, _| {
            let picker = s.picker.as_ref().expect("retained form for stale witness");
            assert!(picker.cancel == visit);
            assert_eq!(
                picker.error,
                Some(PATH_REASON),
                "old footer reason still exists"
            );
        });
        assert!(test.debug_bounds("configuration-refusal-0").is_none());
        assert!(test.debug_bounds("configuration-refusal-1").is_none());
        click(test, "cancel-insert");
        assert_eq!(studio.read_with(test, snapshot), current);
    }
}
