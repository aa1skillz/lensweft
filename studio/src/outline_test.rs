use super::*;
use gpui::{TestAppContext, px, size};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

#[gpui::test]
fn outline_keyboard_enters_nested_picker_and_preserves_history_on_cancel(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    for (width, view) in [(640., "alt-3"), (1320., "alt-2")] {
        cx.simulate_resize(size(px(width), px(500.)));
        cx.simulate_keystrokes(view);
        let before = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.document().clone(),
                d.selected.clone(),
                d.editor().history_state(),
                d.is_dirty(),
                d.editor().undo_depth(),
            )
        });
        cx.simulate_keystrokes("alt-o home down down end");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "review");
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(d.selected, before.1);
            assert_eq!(d.document(), &before.0);
            assert_eq!(d.editor().history_state(), before.2);
        });
        cx.simulate_keystrokes("a");
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().unwrap();
            assert_eq!(picker.target.key(), "insert/intake_valid/else/review");
            assert_eq!(s.workbench.drawer, None);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.picker.is_none());
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "review");
            assert_eq!(d.document(), &before.0);
            assert_eq!(d.editor().history_state(), before.2);
            // Alt+2 may have saved an orientation preference to this draft,
            // so assert the actual before/after dirty state, not clean.
            assert_eq!(d.is_dirty(), before.3);
            assert_eq!(d.editor().undo_depth(), before.4);
            assert!(
                s.canvas_controls.borrow()["node-review"]
                    .focus
                    .is_focused(w)
            );
        });
    }
}

#[gpui::test]
fn outline_selects_and_scrolls_same_id_then_inserts_saves_and_undoes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep.lwflow");
    let copy = dir.path().join("edited.lwflow");
    let node = |id: &str| Node::Action {
        id: Id::new(id).unwrap(),
        action: Action::Log {
            message: "Repeated label".into(),
        },
    };
    let roots = vec![
        node("start"),
        Node::If {
            id: Id::new("guard").unwrap(),
            condition: true,
            then_body: (0..24).map(|i| node(&format!("then-{i}"))).collect(),
            else_body: (0..24).map(|i| node(&format!("else-{i}"))).collect(),
        },
    ];
    let doc = WorkflowDocument::new(Id::new("outline-test").unwrap(), 0, roots).unwrap();
    WorkflowDraft::new("Outline fixture", EditorSession::new(doc.clone()))
        .save_as(&path)
        .unwrap();
    let original = std::fs::read(&path).unwrap();
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(490.)));
    studio.update_in(cx, |s, w, c| s.load_file(path.clone(), w, c));
    cx.simulate_keystrokes("alt-3 alt-o end");
    cx.run_until_parked();
    let list = cx.debug_bounds("outline-scroll").unwrap();
    let active = cx.debug_bounds("outline-else-23").unwrap();
    assert!(list.contains(&active.center()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(d.selected.as_ref().unwrap().as_str(), "else-23");
        assert_eq!(d.document(), &doc);
        let controls = s.canvas_controls.borrow();
        let node = &controls["node-else-23"];
        assert!(node.focus.is_focused(w));
        assert!(
            s.scroll.bounds().contains(&node.bounds.get().center()),
            "selected row {:?}, viewport {:?}, offset {:?}",
            node.bounds.get(),
            s.scroll.bounds(),
            s.scroll.offset()
        );
    });
    cx.simulate_keystrokes("a enter z enter");
    let amended = studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.editor().undo_depth(), 1);
        let Node::If { then_body, else_body, .. } = &d.document().body()[1] else { panic!() };
        assert_eq!(then_body.len(), 24);
        assert_eq!(else_body.len(), 25);
        assert_eq!(else_body[23].id().as_str(), "else-23");
        assert!(matches!(&else_body[24], Node::Action { action: Action::Log { message }, .. } if message == "z"));
        d.document().clone()
    });
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(copy.clone()));
    cx.run_until_parked();
    let reopened = Document::open(copy).unwrap();
    assert_eq!(reopened.editable().unwrap().document(), &amended);
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body(), doc.body());
        assert_eq!(d.document().revision(), amended.revision() + 1);
        assert!(!d.editor().can_undo());
    });
    assert_eq!(std::fs::read(path).unwrap(), original);
}

const OUTLINE_SELECTED: &str = "selected-outline-else";
const OUTLINE_REPLACEMENT: &str = "different-outline-else";

fn outline_selection_fixture() -> WorkflowDocument {
    let id = |value: &str| Id::new(value).unwrap();
    let node = |name: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: "Same label".into(),
        },
    };
    WorkflowDocument::new(
        id("outline-recenter"),
        0,
        vec![Node::If {
            id: id("outer-if"),
            condition: false,
            then_body: (0..32)
                .map(|index| node(&format!("other-{index:02}")))
                .collect(),
            else_body: vec![Node::If {
                id: id("inner-if"),
                condition: false,
                then_body: vec![node("other-nested-arm")],
                else_body: vec![node(OUTLINE_REPLACEMENT), node(OUTLINE_SELECTED)],
            }],
        }],
    )
    .unwrap()
}

fn outline_frame(test: &mut gpui::VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.simulate_next_frame(c);
        w.draw(c).clear(c);
    });
}

fn mount_outline_selection(
    test: &mut TestAppContext,
    locale: Locale,
    width: f32,
    height: f32,
) -> (Entity<Studio>, &mut gpui::VisualTestContext) {
    let (studio, test) = test.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(width), px(height)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        let document = outline_selection_fixture();
        let mut draft = Draft::new(WorkflowDraft::new(
            "Outline existing selection",
            EditorSession::new(document),
        ));
        draft.selected = Some(Id::new(OUTLINE_SELECTED).unwrap());
        s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        w.activate_window();
    });
    test.simulate_keystrokes("alt-3 alt-o home");
    outline_frame(test);
    (studio, test)
}

#[gpui::test]
fn outline_recenter_finds_the_same_selected_step_and_keeps_explicit_designer_reveal(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, width, height) in [(Locale::Vi, 352., 320.), (Locale::En, 1320., 740.)] {
        let (studio, cx) = mount_outline_selection(cx, locale, width, height);
        let id = "outline-selected-outline-else";
        let row = cx
            .debug_bounds(id)
            .expect("mounted exact selected Outline row");
        let viewport = cx.debug_bounds("outline-scroll").unwrap();
        assert!(
            !viewport.contains(&row.center()),
            "SETUP: Home browses away"
        );
        let (wire, history, drawer, scroll) = cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer-if");
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            (
                d.portable_test_wire().unwrap(),
                d.editor().history_state(),
                s.workbench.drawer,
                s.scroll.offset(),
            )
        });

        if locale == Locale::Vi {
            let action = cx.debug_bounds("outline-show-selected").unwrap();
            assert!(action.top() >= px(0.) && action.right() <= px(width));
            cx.simulate_click(action.center(), Default::default());
        } else {
            cx.simulate_keystrokes("ctrl-home");
        }
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.outline_nav.focus.is_focused(w));
            assert_eq!(s.workbench.drawer, drawer);
            assert_eq!(s.scroll.offset(), scroll, "do not pan the Designer");
            assert_eq!(s.outline_nav.cursor, d.selected);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            let ax: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let label = if locale == Locale::Vi {
                "Tìm bước đã chọn trong đề cương"
            } else {
                "Show selected step in Outline"
            };
            assert!(ax["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button" && node["aria"]["label"] == label
            }));
        });
        assert!(
            cx.debug_bounds("outline-scroll")
                .unwrap()
                .contains(&cx.debug_bounds(id).unwrap().center())
        );

        // Enter remains the separately authorized explicit Designer reveal.
        cx.simulate_keystrokes("enter");
        outline_frame(cx);
        outline_frame(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let controls = s.canvas_controls.borrow();
            let exact = &controls[&format!("node-{OUTLINE_SELECTED}")];
            assert!(exact.focus.is_focused(w));
            assert!(s.scroll.bounds().contains(&exact.bounds.get().center()));
            assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_SELECTED);
            assert_eq!(d.portable_test_wire().unwrap(), wire);
            assert_eq!(d.editor().history_state(), history);
            assert_eq!(d.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn outline_recenter_refuses_a_retired_painted_selection_without_retargeting(
    cx: &mut TestAppContext,
) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = mount_outline_selection(cx, Locale::En, 1320., 740.);
    let old = studio.read_with(cx, |s, _| {
        s.outline_selection_target(s.document.editable().unwrap())
            .unwrap()
    });
    studio.update_in(cx, |s, w, c| {
        // Model a current change after paint, without using a different
        // document name or revision to make stale refusal trivially pass.
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new(OUTLINE_REPLACEMENT).unwrap());
        let new = s
            .outline_selection_target(s.document.editable().unwrap())
            .unwrap();
        assert_ne!(new.painted_selection_id(), old.painted_selection_id());
        assert!(!s.show_outline_selection(&old, w, c));
        assert_eq!(s.outline_nav.cursor.as_ref().unwrap().as_str(), "outer-if");
        assert!(s.outline_nav.focus.is_focused(w));
        c.notify();
    });
    outline_frame(cx);
    cx.simulate_keystrokes("ctrl-home");
    outline_frame(cx);
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(s.outline_nav.cursor, d.selected);
        assert_eq!(d.selected.as_ref().unwrap().as_str(), OUTLINE_REPLACEMENT);
        assert_eq!(d.editor().undo_depth(), 0);
    });
}
