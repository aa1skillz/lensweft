use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::Rc,
};

use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Bounds, Entity, EntityInputHandler, Focusable,
    Keystroke, Window, WindowBounds, WindowOptions, point, px, size,
};

use super::{Studio, bind_keys};
use crate::model::{Draft, View, node_detail};

#[test]
fn keyboard_insertion_and_property_edits_share_cross_view_undo() {
    let outcome = Rc::new(Cell::new(None));
    let test_outcome = Rc::clone(&outcome);
    gpui_platform::headless()
        .with_assets(crate::style::Assets)
        .run(move |cx| {
            bind_keys(cx);
            crate::input::bind_keys(cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(1320.), px(820.)),
                    })),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| Studio::new(window, cx)),
            );
            cx.spawn(async move |cx: &mut AsyncApp| {
                let opened = opened.await;
                // Stop the event loop before reporting an assertion failure to the test runner.
                test_outcome.set(Some(catch_unwind(AssertUnwindSafe(|| {
                    let handle: AnyWindowHandle = opened.expect("open headless Studio").into();
                    handle
                        .update(cx, |root, window, cx| {
                            let studio = root.downcast::<Studio>().expect("Studio root");
                            exercise_focus_geometry(&studio, window, cx);
                            exercise_action_search(&studio, window, cx);
                            exercise_keyboard_sequence(&studio, window, cx);
                            exercise_literal_round_trip(&studio, window, cx);
                            exercise_catalog_node(&studio, window, cx);
                        })
                        .expect("run keyboard sequence");
                }))));
                cx.update(|cx| cx.quit());
            })
            .detach();
        });

    if let Err(panic) = outcome.take().expect("headless test completed") {
        resume_unwind(panic);
    }
}

fn draft<'a>(studio: &Entity<Studio>, cx: &'a App) -> &'a Draft {
    studio
        .read(cx)
        .document
        .editable()
        .expect("editable sample")
}

fn exercise_focus_geometry(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    press(window, cx, &["alt-3"]);
    let trigger = studio.read(cx).view_trigger.clone();
    let initial = studio.read(cx).dark;
    window.focus(&trigger, cx);
    press(window, cx, &["enter", "down", "escape"]);
    assert!(trigger.is_focused(window));
    assert_eq!(studio.read(cx).dark, initial);
    assert!(studio.read(cx).menu.is_none());
    for dark in [true, false] {
        window.focus(&trigger, cx);
        press(window, cx, &["space"]);
        assert!(studio.read(cx).menu == Some(super::Menu::View));
        press(
            window,
            cx,
            if dark {
                &["end", "enter"]
            } else {
                &["home", "space"]
            },
        );
        assert_eq!(studio.read(cx).dark, dark);
        assert!(studio.read(cx).menu.is_none());
        assert!(trigger.is_focused(window));
        assert!(!draft(studio, cx).is_dirty());
        assert!(!draft(studio, cx).editor().can_undo());
        window.refresh();
        window.draw(cx).clear(cx);
        // The six unavailable destinations must not enter the Tab order.
        let workflows = studio.read(cx).workflow_focus.clone();
        let original_size = window.viewport_size();
        for viewport in [
            size(px(911.), px(512.)),
            size(px(640.), px(430.)),
            original_size,
        ] {
            window.resize(viewport);
            window.bounds_changed(cx);
            assert_eq!(window.viewport_size(), viewport);
            press(window, cx, &["shift-tab"]);
            assert!(workflows.is_focused(window));
            press(window, cx, &["tab"]);
            assert!(trigger.is_focused(window));
            press(
                window,
                cx,
                &["tab", "enter", "tab", "shift-tab", "x", "x", "enter"],
            );
            assert!(studio.read(cx).palette.is_some());
            assert!(studio.read(cx).picker.is_none());
            press(window, cx, &["escape"]);
            assert!(studio.read(cx).search_trigger.is_focused(window));
            press(window, cx, &["space", "a", "d", "d", "enter"]);
            assert!(studio.read(cx).palette.is_none());
            assert!(studio.read(cx).picker.is_some());
            press(window, cx, &["escape"]);
            assert!(studio.read(cx).search_trigger.is_focused(window));
            press(window, cx, &["shift-tab"]);
            assert!(trigger.is_focused(window));
        }
        press(
            window,
            cx,
            &["shift-tab", if dark { "enter" } else { "space" }],
        );
        assert!(studio.read(cx).focus.is_focused(window));
        let slot = studio.read(cx).canvas_controls.borrow()["insert/intake_valid/else/~"].clone();
        let before = slot.bounds.get();
        assert!(before.size.width > px(0.));
        window.focus(&slot.focus, cx);
        press(window, cx, &["shift-tab", "tab"]);
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(slot.focus.is_focused(window));
        assert_eq!(slot.bounds.get(), before);
        press(window, cx, &["ctrl-k"]);
        let command_focus = window.focused(cx).unwrap();
        assert!(!slot.focus.is_focused(window));
        for key in ["down", "up", "tab", "shift-tab"] {
            press(window, cx, &[key]);
            assert!(command_focus.is_focused(window));
        }
        press(window, cx, &["escape"]);
        assert!(slot.focus.is_focused(window));
        press(
            window,
            cx,
            &["ctrl-k", "i", "n", "s", "e", "r", "t", "enter"],
        );
        assert!(studio.read(cx).palette.is_none());
        let picker = studio.read(cx).picker.as_ref().unwrap();
        assert_eq!(picker.target.key(), "insert/intake_valid/else/~");
        assert_eq!(picker.value(cx), "");
        let search_focus = picker.phase.focus_handle(cx);
        assert!(search_focus.is_focused(window));
        press(window, cx, &["ctrl-k"]);
        assert!(studio.read(cx).palette.is_none());
        assert!(search_focus.is_focused(window));
        press(window, cx, &["escape"]);
        assert!(studio.read(cx).picker.is_none());
        assert!(slot.focus.is_focused(window));
        assert_eq!(draft(studio, cx).document().revision(), 0);
    }
    window.focus(&studio.read(cx).focus.clone(), cx);
    press(window, cx, &["alt-1"]);
}

fn exercise_action_search(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let original = draft(studio, cx).document().clone();
    let selected = draft(studio, cx).selected.clone();
    let scroll = studio.read(cx).scroll.offset();
    let trigger = studio.read(cx).focus.clone();
    window.focus(&trigger, cx);
    press(window, cx, &["a", "l", "o", "g", "ctrl-a"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    let focus = picker.phase.focus_handle(cx);
    assert!(focus.is_focused(window));
    for locale in [super::Locale::Vi, super::Locale::En] {
        press(
            window,
            cx,
            &["tab", "tab", "enter", "shift-tab", "shift-tab"],
        );
        let picker = studio.read(cx).picker.as_ref().unwrap();
        let super::Phase::Search(search) = &picker.phase else {
            panic!("language switch must preserve the search field")
        };
        assert_eq!(picker.filter.locale, locale);
        assert_eq!(search.value(cx), "log");
        assert_eq!(search.selection(cx), Some((0, 3)));
        assert!(focus.is_focused(window));
        assert_eq!(studio.read(cx).scroll.offset(), scroll);
        assert_eq!(draft(studio, cx).selected, selected);
    }
    press(window, cx, &["x", "ctrl-z"]);
    assert_eq!(studio.read(cx).picker.as_ref().unwrap().value(cx), "x");
    press(window, cx, &["escape"]);
    assert!(trigger.is_focused(window));
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());
}

fn exercise_keyboard_sequence(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let initial = draft(studio, cx);
    let original = initial.document().clone();
    assert!(initial.view == View::Flowchart);

    press(
        window,
        cx,
        &[
            "a", "b", "r", "o", "w", "s", "e", "r", "/", "n", "a", "v", "i", "g", "a", "t", "i",
            "o", "n", "enter",
        ],
    );
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.value(cx), "browser/navigation");
    assert_eq!(picker.filter.results(picker.value(cx)).len(), 4);
    assert!(picker.available(cx).is_none());
    press(window, cx, &["x", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(picker.filter.results(picker.value(cx)).is_empty());
    press(window, cx, &["escape"]);
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());

    press(window, cx, &["a", "w", "a", "i", "t", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(picker.searching());
    assert!(picker.available(cx).is_none());
    assert_eq!(picker.filter.results(picker.value(cx)).len(), 2);
    press(window, cx, &["tab", "enter", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(
        picker.filter.results(picker.value(cx))[0].id,
        "desktop.wait"
    );
    press(window, cx, &["tab", "space", "shift-tab", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.filter.group_name(), "Tự động hóa trình duyệt");
    assert_eq!(
        picker.filter.results(picker.value(cx))[0].id,
        "browser.wait"
    );
    press(window, cx, &["shift-tab", "enter"]);
    assert!(studio.read(cx).picker.as_ref().unwrap().searching());
    press(window, cx, &["escape"]);
    assert!(studio.read(cx).picker.is_none());
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());

    // The rail and the next picker retain the session language after Escape.
    assert_eq!(studio.read(cx).locale, super::Locale::Vi);
    let expected = draft(studio, cx).target_after_selection();
    press(
        window,
        cx,
        &[
            "ctrl-k", "c", "h", "e", "n", "space", "s", "a", "u", "enter",
        ],
    );
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().target.slot,
        expected.slot
    );
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().filter.locale,
        super::Locale::Vi
    );
    // Switch twice without losing the query or the current group.
    press(window, cx, &["g", "h", "i", "tab", "enter", "tab", "enter"]);
    assert_eq!(studio.read(cx).locale, super::Locale::En);
    press(window, cx, &["space"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.filter.locale, super::Locale::Vi);
    assert_eq!(picker.filter.group_name(), "Hệ thống và tương tác");
    assert_eq!(picker.value(cx), "ghi");
    press(window, cx, &["tab", "enter"]);
    let super::Phase::Configure(entry, _) = studio.read(cx).picker.as_ref().unwrap().phase else {
        panic!("expected message form")
    };
    assert_eq!((entry.id, entry.version), ("system.log", 1));
    assert_eq!(entry.fields, &[crate::catalog::Field::Input("message")]);
    press(window, cx, &["x", "enter"]);
    let after_insert = draft(studio, cx);
    let committed = after_insert.document().clone();
    let inserted = after_insert
        .selected
        .clone()
        .expect("inserted node selected");
    assert_eq!(committed.revision(), original.revision() + 1);
    assert_eq!(node_detail(after_insert.selected_node().unwrap()), "x");
    assert!(after_insert.editor().can_undo());

    press(window, cx, &["alt-3", "a", "l", "o", "g", "enter", "y"]);
    assert!(draft(studio, cx).view == View::Steps);
    let picker = studio.read(cx).picker.as_ref().expect("pending insertion");
    assert_eq!(picker.value(cx), "y");
    press(window, cx, &["ctrl-z"]);
    assert!(studio.read(cx).picker.is_some());
    assert_eq!(draft(studio, cx).document(), &committed);

    press(window, cx, &["escape"]);
    assert!(studio.read(cx).picker.is_none());
    let after_cancel = draft(studio, cx);
    assert!(after_cancel.view == View::Steps);
    assert_eq!(after_cancel.document(), &committed);
    assert_eq!(after_cancel.selected.as_ref(), Some(&inserted));
    assert!(after_cancel.editor().can_undo());

    press(
        window,
        cx,
        &[
            "ctrl-k", "h", "o", "a", "n", "space", "t", "a", "c", "enter",
        ],
    );
    assert!(studio.read(cx).palette.is_none());
    let after_undo = draft(studio, cx);
    assert_eq!(after_undo.document().body(), original.body());
    assert_eq!(after_undo.document().revision(), committed.revision() + 1);
    assert!(after_undo.selected.is_none());
    assert!(!after_undo.editor().can_undo());
    press(window, cx, &["alt-1"]);
    let flowchart = draft(studio, cx);
    assert!(flowchart.view == View::Flowchart);
    assert_eq!(flowchart.document().body(), original.body());
    assert_eq!(flowchart.document().revision(), committed.revision() + 1);

    press(
        window,
        cx,
        &["alt-3", "a", "enter", "z", "tab", "tab", "enter"],
    );
    assert_eq!(node_detail(draft(studio, cx).selected_node().unwrap()), "z");
    press(window, cx, &["alt-1", "ctrl-z"]);
    let restored = draft(studio, cx);
    assert!(restored.view == View::Flowchart);
    assert_eq!(restored.document().body(), original.body());
    assert_eq!(restored.document().revision(), original.revision() + 4);
    assert!(!restored.editor().can_undo());

    let restored_document = restored.document().clone();
    // Up wraps to Horizontal, Down returns to Insert, then Up twice selects Vertical.
    press(window, cx, &["ctrl-k", "up", "down", "up", "up", "enter"]);
    assert!(studio.read(cx).palette.is_none());
    assert!(studio.read(cx).picker.is_none());
    assert_eq!(draft(studio, cx).document(), &restored_document);

    // Even when the original structure returns, the captured revision is stale.
    press(window, cx, &["ctrl-k"]);
    studio.update(cx, |this, _| {
        let draft = this.document.editable_mut().unwrap();
        draft
            .insert(&draft.target_after_selection(), &super::LOG, "temporary")
            .unwrap();
        draft.undo().unwrap();
    });
    let before = draft(studio, cx).document().clone();
    press(window, cx, &["enter"]);
    assert!(studio.read(cx).palette.is_none());
    assert!(studio.read(cx).picker.is_none());
    assert!(studio.read(cx).error);
    assert_eq!(draft(studio, cx).document(), &before);
    assert!(!draft(studio, cx).editor().can_undo());
}

fn exercise_literal_round_trip(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested.lwflow");
    let bytes = include_bytes!("../../crates/lensweft-editor/tests/fixtures/studio-v1.lwflow");
    std::fs::write(&path, bytes).unwrap();
    let selected = lensweft_editor::Id::new("left").unwrap();
    studio.update(cx, |this, cx| {
        this.load_file(path.clone(), window, cx);
        this.document.editable_mut().unwrap().selected = Some(selected.clone());
    });
    let original = draft(studio, cx).document().clone();
    let literal = "  false\nCà phê ☕  ";
    assert_eq!(
        node_detail(draft(studio, cx).selected_node().unwrap()),
        literal
    );

    press(window, cx, &["alt-3"]);
    window.focus(&studio.read(cx).message_focus.clone(), cx);
    press(window, cx, &["enter"]);
    let edit = studio.read(cx).property.as_ref().unwrap();
    assert_eq!(edit.input.read(cx).value(), literal);
    press(window, cx, &["ctrl-a", "x", "ctrl-z", "ctrl-s", "escape"]);
    assert!(studio.read(cx).property.is_none());
    assert!(studio.read(cx).message_focus.is_focused(window));
    let after_cancel = draft(studio, cx);
    assert_eq!(after_cancel.selected.as_ref(), Some(&selected));
    assert_eq!(after_cancel.document(), &original);
    assert!(!after_cancel.is_dirty());
    assert!(!after_cancel.editor().can_undo());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    // An unchanged Apply and a rejected blank draft consume no revisions.
    press(window, cx, &["enter", "enter"]);
    assert!(studio.read(cx).property.is_none());
    press(window, cx, &["enter", "ctrl-a", "backspace", "enter"]);
    let edit = studio.read(cx).property.as_ref().unwrap();
    assert!(edit.error.is_some());
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).is_dirty());

    // Feed the same UTF-16 input handler as a paste/IME commit, then type a line break.
    let input = edit.input.clone();
    input.update(cx, |input, cx| {
        input.replace_and_mark_text_in_range(None, "Đã", None, window, cx)
    });
    press(window, cx, &["ctrl-k", "enter", "escape"]);
    assert!(studio.read(cx).palette.is_none());
    assert_eq!(studio.read(cx).property.as_ref().unwrap().input, input);
    assert!(input.focus_handle(cx).is_focused(window));
    assert!(input.read(cx).is_composing());
    assert_eq!(input.read(cx).value(), "Đã");
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());
    let prefix = "  Đã nhận ☕\r\n\tCà phê  ";
    input.update(cx, |input, cx| {
        input.replace_text_in_range(None, prefix, window, cx)
    });
    let workflows = studio.read(cx).workflow_focus.clone();
    let original_size = window.viewport_size();
    window.resize(size(px(911.), px(512.)));
    window.bounds_changed(cx);
    press(window, cx, &["ctrl-k"]);
    assert!(studio.read(cx).palette.is_none());
    assert!(input.focus_handle(cx).is_focused(window));
    assert_eq!(input.read(cx).value(), prefix);
    window.focus(&workflows, cx);
    press(window, cx, &["enter"]);
    window.resize(original_size);
    window.bounds_changed(cx);
    assert!(input.focus_handle(cx).is_focused(window));
    assert_eq!(studio.read(cx).property.as_ref().unwrap().input, input);
    assert_eq!(input.read(cx).value(), prefix);
    assert_eq!(draft(studio, cx).selected.as_ref(), Some(&selected));
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());
    press(
        window,
        cx,
        &[
            "shift-enter",
            "a",
            "up",
            "down",
            "space",
            "space",
            "tab",
            "tab",
            "enter",
        ],
    );
    let expected = format!("{prefix}\na  ");
    assert!(studio.read(cx).property.is_none());
    let edited = draft(studio, cx);
    assert!(edited.is_dirty());
    assert_eq!(
        studio.read(cx).document_label(),
        "nested.lwflow, unsaved changes"
    );
    assert_eq!(edited.selected.as_ref(), Some(&selected));
    assert_eq!(node_detail(edited.selected_node().unwrap()), expected);
    let committed = edited.document().clone();
    assert_eq!(committed.revision(), original.revision() + 1);

    // Another tentative edit cannot consume the committed edit's Undo.
    press(window, cx, &["enter", "ctrl-a", "x", "ctrl-z", "escape"]);
    assert_eq!(draft(studio, cx).document(), &committed);
    assert!(draft(studio, cx).editor().can_undo());
    window.focus(&studio.read(cx).view_trigger.clone(), cx);
    press(window, cx, &["enter", "down", "enter"]);
    assert!(studio.read(cx).dark);
    assert_eq!(draft(studio, cx).document(), &committed);
    assert_eq!(draft(studio, cx).selected.as_ref(), Some(&selected));
    assert!(draft(studio, cx).editor().can_undo());
    press(window, cx, &["ctrl-s"]);
    assert_eq!(studio.read(cx).document_label(), "nested.lwflow");
    assert!(!draft(studio, cx).is_dirty());
    press(window, cx, &["alt-2", "ctrl-z"]);
    let undone = draft(studio, cx);
    assert!(undone.view == View::Flowchart);
    assert_eq!(undone.selected.as_ref(), Some(&selected));
    assert_eq!(undone.document().body(), original.body());
    assert_eq!(undone.document().revision(), original.revision() + 2);
    assert!(!undone.editor().can_undo());
    assert!(undone.is_dirty());
    assert_eq!(
        studio.read(cx).document_label(),
        "nested.lwflow, unsaved changes"
    );

    // Reopen the saved revision, independent of the subsequent in-memory Undo.
    studio.update(cx, |this, cx| {
        this.load_file(path.clone(), window, cx);
        this.document.editable_mut().unwrap().selected = Some(selected.clone());
    });
    let reopened = draft(studio, cx);
    assert_eq!(reopened.document(), &committed);
    assert_eq!(node_detail(reopened.selected_node().unwrap()), expected);
    assert_eq!(
        reopened.node_title(reopened.selected_node().unwrap()),
        "Branch start"
    );
    assert!(!reopened.editor().can_undo());
    assert!(!reopened.is_dirty());
}

fn exercise_catalog_node(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trim.lwflow");
    let fixture = r#"{
        "schema_version":1,"workflow_id":"intake_review","name":"Trim","revision":7,
        "variables":[{"id":"dest","name":"Result","type":"Text","scope":"local"}],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[{"kind":"action","id":"intake","action":"text.trim","version":1,
          "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" sample "}}},
          "outputs":{"text":"dest"}}]
    }"#;
    std::fs::write(&path, fixture).unwrap();
    studio.update(cx, |this, cx| this.load_file(path.clone(), window, cx));
    window.refresh();
    window.draw(cx).clear(cx);
    let control = studio.read(cx).canvas_controls.borrow()["node-intake"].clone();
    assert!(control.bounds.get().size.width > px(0.));
    let position = control.bounds.get().center();
    let button = gpui::MouseButton::Left;
    window.dispatch_event(
        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(
        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    press(window, cx, &["alt-3"]);
    let current = draft(studio, cx);
    assert!(current.view == View::Steps);
    let node = current
        .selected_node()
        .expect("selection survives switching to Steps");
    assert_eq!(node.id().as_str(), "intake");
    assert_eq!(current.node_title(node), "Trim text");
    assert_eq!(node_detail(node), "text.trim");
    let lensweft_editor::Node::Action { action, .. } = node else {
        panic!("expected action")
    };
    assert_eq!(super::execution_status(action), "Unsupported");
    assert!(current.message_target().is_none());
    assert!(matches!(
        super::node_icon(node),
        crate::style::Icon::Actions
    ));
    assert!(!current.is_dirty());
    let original = current.document().clone();
    studio.update(cx, |this, cx| this.edit_message(window, cx));
    assert!(studio.read(cx).property.is_none());

    // Insert the existing log action after the selected catalog node.
    press(window, cx, &["a", "enter", "x", "enter", "ctrl-s"]);
    let saved = draft(studio, cx).document().clone();
    assert_eq!(saved.revision(), 8);
    assert_eq!(saved.body().first(), original.body().first());
    assert_eq!(saved.body().len(), 2);
    assert!(!draft(studio, cx).is_dirty());
    press(window, cx, &["alt-1", "ctrl-z"]);
    let undone = draft(studio, cx);
    assert!(undone.view == View::Flowchart);
    assert_eq!(undone.document().body(), original.body());
    assert_eq!(undone.document().revision(), 9);
    assert!(!undone.editor().can_undo());
    studio.update(cx, |this, cx| this.load_file(path.clone(), window, cx));
    assert_eq!(draft(studio, cx).document(), &saved);

    let future = fixture.replace(r#""version":1"#, r#""version":2"#);
    std::fs::write(&path, &future).unwrap();
    studio.update(cx, |this, cx| this.load_file(path.clone(), window, cx));
    press(window, cx, &["ctrl-s", "ctrl-z", "a"]);
    let state = studio.read(cx);
    assert!(state.picker.is_none() && state.property.is_none());
    let super::Document::ReadOnly { workflow, .. } = &state.document else {
        panic!("unknown version must be read-only")
    };
    assert_eq!(workflow.original_bytes(), future.as_bytes());
    assert_eq!(std::fs::read_to_string(path).unwrap(), future);
}

fn press(window: &mut Window, cx: &mut App, keys: &[&'static str]) {
    for key in keys {
        // Update the dispatch tree and text input after a view or picker changes.
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
            "{key} in {keys:?}"
        );
    }
}
