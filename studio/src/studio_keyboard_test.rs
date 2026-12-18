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
                            exercise_settings(&studio, window, cx);
                            exercise_focus_geometry(&studio, window, cx);
                            exercise_action_search(&studio, window, cx);
                            exercise_keyboard_sequence(&studio, window, cx);
                            exercise_literal_round_trip(&studio, window, cx);
                            exercise_library(&studio, window, cx);
                            exercise_catalog_node(&studio, window, cx);
                            exercise_file_reads(&studio, window, cx);
                            exercise_condition(&studio, window, cx);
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

#[gpui::test]
fn opened_status_uses_the_language_at_each_keyboard_open(cx: &mut gpui::TestAppContext) {
    use super::Locale;

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) =
        cx.add_window_view(|window, app| Studio::with_preferences(window, app, Err(())));
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(1320.), px(820.)));
    let dir = tempfile::tempdir().unwrap();
    let editable = dir.path().join("kiểm-tra.lwflow");
    let read_only = dir.path().join("chỉ-đọc.lwflow");
    let bytes = include_str!("../../crates/lensweft-editor/tests/fixtures/studio-v1.lwflow");
    let unsupported = bytes.replace(r#""schema_version": 1"#, r#""schema_version": 2"#);
    assert_ne!(unsupported, bytes);
    std::fs::write(&editable, bytes).unwrap();
    std::fs::write(&read_only, &unsupported).unwrap();

    let open = |cx: &mut gpui::VisualTestContext, path: &std::path::Path| {
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path.to_path_buf()]));
        cx.run_until_parked();
        studio.read_with(cx, |state, _| {
            assert!(!state.error && !state.file_busy);
            assert_eq!(
                state.document.path(),
                Some(path.canonicalize().unwrap().as_path())
            );
        });
    };

    let status = |cx: &mut gpui::VisualTestContext, expected: &str| {
        cx.run_until_parked();
        cx.update(|window, app| {
            assert_eq!(studio.read(app).status_text().as_ref(), expected);
            let tree: serde_json::Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            let prefix = format!("{expected} · ");
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Status"
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.starts_with(&prefix))
            }));
        });
    };

    assert_eq!(studio.read_with(cx, |state, _| state.locale), Locale::En);
    open(cx, &editable);
    studio.read_with(cx, |state, _| {
        assert!(state.document.editable().is_some());
    });
    status(cx, "Opened kiểm-tra.lwflow");

    // Appearance changes presentation, not an already recorded file result.
    cx.update(|window, app| apply_other_language(&studio, window, app));
    studio.read_with(cx, |state, _| {
        assert_eq!(state.locale, Locale::Vi);
    });
    status(cx, "Opened kiểm-tra.lwflow");

    open(cx, &read_only);
    studio.read_with(cx, |state, _| {
        assert!(matches!(&state.document, super::Document::ReadOnly { .. }));
    });
    status(cx, "Đã mở chỉ-đọc.lwflow ở chế độ chỉ đọc");
    open(cx, &editable);
    studio.read_with(cx, |state, _| {
        assert!(state.document.editable().is_some());
    });
    status(cx, "Đã mở kiểm-tra.lwflow");
    assert_eq!(std::fs::read(&editable).unwrap(), bytes.as_bytes());
    assert_eq!(std::fs::read(&read_only).unwrap(), unsupported.as_bytes());
}

fn draft<'a>(studio: &Entity<Studio>, cx: &'a App) -> &'a Draft {
    studio
        .read(cx)
        .document
        .editable()
        .expect("editable sample")
}

fn choose_view_theme(studio: &Entity<Studio>, window: &mut Window, cx: &mut App, dark: bool) {
    let initial = studio.read(cx).dark;
    press(window, cx, &["end", "enter"]);
    let controls = studio.read(cx).settings.as_ref().unwrap().controls.clone();
    window.focus(&controls[2 + usize::from(dark)], cx);
    press(window, cx, &["space"]);
    assert_eq!(studio.read(cx).dark, initial);
    window.focus(&controls[7], cx);
    press(window, cx, &["enter"]);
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
        choose_view_theme(studio, window, cx, dark);
        assert_eq!(studio.read(cx).dark, dark);
        assert!(studio.read(cx).menu.is_none());
        assert!(trigger.is_focused(window));
        assert!(!draft(studio, cx).is_dirty());
        assert!(!draft(studio, cx).editor().can_undo());
        window.refresh();
        window.draw(cx).clear(cx);
        // Only Workflows and Settings enter the rail Tab order.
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
            assert!(studio.read(cx).file_trigger.is_focused(window));
            press(window, cx, &["shift-tab"]);
            assert!(studio.read(cx).settings_trigger.is_focused(window));
            press(window, cx, &["shift-tab"]);
            assert!(workflows.is_focused(window));
            press(window, cx, &["tab", "tab", "tab"]);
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
            &[
                "shift-tab",
                "shift-tab",
                "shift-tab",
                if dark { "enter" } else { "space" },
            ],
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
        studio.update(cx, |this, cx| this.open_settings(window, cx));
        assert!(studio.read(cx).settings.is_none() && command_focus.is_focused(window));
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
        studio.update(cx, |this, cx| this.open_settings(window, cx));
        assert!(studio.read(cx).settings.is_none() && search_focus.is_focused(window));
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
    assert!(
        entry
            .fields()
            .map(|f| (&f.role, f.key))
            .eq([(&lensweft_catalog::Role::Input, "message")])
    );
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
    // The picker owns text input. Canvas-only keys may be unhandled here.
    window.refresh();
    window.draw(cx).clear(cx);
    for key in ["alt-up", "alt-down", "shift-f10", "delete"] {
        window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
        assert_eq!(studio.read(cx).picker.as_ref().unwrap().value(cx), "y");
        assert_eq!(draft(studio, cx).document(), &committed);
    }
    press(window, cx, &["ctrl-z"]);
    assert!(studio.read(cx).menu.is_none());
    assert!(studio.read(cx).picker.is_some());
    assert_eq!(draft(studio, cx).document(), &committed);

    press(window, cx, &["escape"]);
    assert!(studio.read(cx).picker.is_none());
    let after_cancel = draft(studio, cx);
    assert!(after_cancel.view == View::Steps);
    assert_eq!(after_cancel.document(), &committed);
    assert_eq!(after_cancel.selected.as_ref(), Some(&inserted));
    assert!(after_cancel.editor().can_undo());
    assert!(after_cancel.is_dirty());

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
    assert!(!after_undo.is_dirty());
    assert!(studio.update(cx, |this, cx| this.should_close(window, cx)));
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
    studio.update(cx, |this, cx| {
        this.execute(super::palette::Command::Delete, window, cx);
        this.execute(super::palette::Command::Later, window, cx);
        this.open_node_menu(None, window, cx);
        assert!(this.menu.is_none());
        this.open_settings(window, cx);
        this.add_library_result(original.revision(), window, cx);
    });
    assert!(studio.read(cx).settings.is_none() && studio.read(cx).picker.is_none());
    assert!(input.focus_handle(cx).is_focused(window));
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
    assert_eq!(studio.read(cx).locale, super::Locale::Vi);
    assert_eq!(
        studio.read(cx).document_label(),
        "nested.lwflow, có thay đổi chưa lưu"
    );
    assert_eq!(edited.selected.as_ref(), Some(&selected));
    assert_eq!(node_detail(edited.selected_node().unwrap()), expected);
    let committed = edited.document().clone();
    assert_eq!(committed.revision(), original.revision() + 1);

    // Another tentative edit cannot consume the committed edit's Undo.
    press(window, cx, &["enter", "ctrl-a", "x", "ctrl-z", "escape"]);
    assert_eq!(draft(studio, cx).document(), &committed);
    assert!(draft(studio, cx).editor().can_undo());
    let dirty_bytes = draft(studio, cx).workflow_bytes();
    apply_other_language(studio, window, cx);
    assert_eq!(studio.read(cx).locale, super::Locale::En);
    assert_eq!(
        studio.read(cx).document_label(),
        "nested.lwflow, unsaved changes"
    );
    assert_eq!(draft(studio, cx).workflow_bytes(), dirty_bytes);
    assert!(draft(studio, cx).is_dirty() && draft(studio, cx).editor().can_undo());
    window.focus(&studio.read(cx).view_trigger.clone(), cx);
    press(window, cx, &["enter"]);
    choose_view_theme(studio, window, cx, true);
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
        "variables":[{"id":"dest","name":"Result","type":"Text","scope":"local"},
                     {"id":"path_in","name":"Document","type":"FilePath","scope":"input"},
                     {"id":"encoding_in","name":"Charset","type":"Text","scope":"input"},
                     {"id":"out","name":"Result","type":"Text","scope":"output"},
                     {"id":"source_rows","name":"Data","type":"DataTable","scope":"input"},
                     {"id":"local_rows","name":"Data","type":"DataTable","scope":"local"},
                     {"id":"output_rows","name":"Data","type":"DataTable","scope":"output"}],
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
    assert_eq!(
        super::execution_status(action, super::Locale::En),
        "Unsupported"
    );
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

    exercise_file_variables(studio, window, cx);
    exercise_csv_variables(studio, window, cx);
    let future = fixture.replace(r#""version":1"#, r#""version":2"#);
    std::fs::write(&path, &future).unwrap();
    studio.update(cx, |this, cx| this.load_file(path.clone(), window, cx));
    apply_other_language(studio, window, cx);
    studio.update(cx, |this, cx| this.add_library_result(7, window, cx));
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

fn apply_other_language(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let prior = studio.read(cx).locale;
    let gear = studio.read(cx).settings_trigger.clone();
    window.focus(&gear, cx);
    press(window, cx, &["space"]);
    let controls = studio.read(cx).settings.as_ref().unwrap().controls.clone();
    window.focus(&controls[usize::from(prior == super::Locale::En)], cx);
    press(window, cx, &["space"]);
    window.refresh();
    window.draw(cx).clear(cx);
    window.dispatch_keystroke(Keystroke::parse("ctrl-z").unwrap(), cx);
    window.focus(&controls[7], cx);
    press(window, cx, &["enter"]);
    assert!(gear.is_focused(window));
    assert_ne!(studio.read(cx).locale, prior);
}

fn exercise_settings(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use super::Locale;
    let original = window.viewport_size();
    press(window, cx, &["alt-3"]);
    let gear = studio.read(cx).settings_trigger.clone();
    let snapshot = |cx: &App| {
        let d = draft(studio, cx);
        (
            d.workflow_bytes(),
            d.document().revision(),
            d.selected.clone(),
            d.is_dirty(),
            d.editor().can_undo(),
            studio.read(cx).scroll.offset(),
        )
    };
    for viewport in [size(px(1366.), px(768.)), size(px(640.), px(430.))] {
        window.resize(viewport);
        window.bounds_changed(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        studio.read(cx).scroll.set_offset(point(px(0.), px(-20.)));
        window.refresh();
        window.draw(cx).clear(cx);
        if Studio::compact(window) {
            window.focus(&studio.read(cx).library_trigger.clone(), cx);
            press(window, cx, &["space"]);
            assert!(
                studio
                    .read(cx)
                    .library_search
                    .focus_handle(cx)
                    .is_focused(window)
            );
            press(window, cx, &["escape"]);
            assert!(studio.read(cx).library_trigger.is_focused(window));
            assert!(!studio.read(cx).show_panel(super::Panel::Actions, window));
            // Measure live rows after Escape has dismissed the compact drawer.
            press(window, cx, &["enter"]);
            assert!(studio.read(cx).show_panel(super::Panel::Actions, window));
        }
        window.refresh();
        window.draw(cx).clear(cx);
        studio
            .read(cx)
            .library_scroll
            .set_offset(point(px(0.), px(-16.)));
        window.refresh();
        window.draw(cx).clear(cx);
        let scroll = studio.read(cx).library_scroll.offset();
        for locale in [Locale::Vi, Locale::En] {
            for dark in [true, false] {
                for comfortable in [true, false] {
                    let before = snapshot(cx);
                    window.focus(&gear, cx);
                    press(window, cx, &["space"]);
                    let controls = studio.read(cx).settings.as_ref().unwrap().controls.clone();
                    if controls[1].is_focused(window) {
                        press(window, cx, &["shift-tab"]);
                    }
                    assert!(controls[0].is_focused(window));
                    press(window, cx, &["shift-tab"]);
                    assert!(controls[7].is_focused(window));
                    press(window, cx, &["tab"]);
                    for key in ["a", "alt-1", "ctrl-k", "ctrl-z", "ctrl-s", "ctrl-o"] {
                        window.refresh();
                        window.draw(cx).clear(cx);
                        window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                        let state = studio.read(cx);
                        assert!(
                            !state.file_busy && state.picker.is_none() && state.palette.is_none()
                        );
                        assert!(draft(studio, cx).view == View::Steps);
                        assert!(controls[0].is_focused(window));
                    }
                    for (index, control) in controls.iter().enumerate() {
                        assert!(control.is_focused(window));
                        if [
                            usize::from(locale == Locale::Vi),
                            2 + usize::from(dark),
                            4 + usize::from(comfortable),
                        ]
                        .contains(&index)
                        {
                            press(window, cx, &["space"]);
                            assert!(control.is_focused(window));
                        }
                        if index < 7 {
                            press(window, cx, &["tab"]);
                        }
                    }
                    press(window, cx, &["enter"]);
                    window.refresh();
                    window.draw(cx).clear(cx);
                    let state = studio.read(cx);
                    assert_eq!(
                        (state.locale, state.dark, state.comfortable),
                        (locale, dark, comfortable)
                    );
                    assert!(gear.is_focused(window) && state.settings.is_none());
                    assert_eq!(before, snapshot(cx));
                    assert_eq!(state.library_scroll.offset(), scroll);
                    let list = &state.library_scroll;
                    let entries = state.library_results(cx);
                    let mut enabled = Vec::new();
                    for group in entries.chunk_by(|a, b| a.group == b.group) {
                        enabled.push(false); // heading
                        enabled.extend(group.iter().map(|e| e.can_insert()));
                    }
                    let rows: Vec<_> = (0..enabled.len())
                        .map(|i| list.bounds_for_item(i).unwrap())
                        .collect();
                    assert!(list.bounds_for_item(rows.len()).is_none());
                    assert!(
                        rows.windows(2)
                            .all(|pair| pair[0].bottom() <= pair[1].top())
                    );
                    assert!(list.bounds().size.height >= px(64.));
                    for (index, row) in rows.iter().enumerate() {
                        let expected = if enabled[index] {
                            state.row_height().max(32.)
                        } else {
                            state.row_height()
                        };
                        assert_eq!(row.size.height, px(expected));
                        assert!(
                            row.left() >= list.bounds().left()
                                && row.right() <= list.bounds().right()
                        );
                    }
                    eprintln!(
                        "Library {viewport:?} {locale:?} dark={dark} comfortable={comfortable} {:?} scroll={scroll:?} last={:?}",
                        list.bounds(),
                        rows.last().unwrap()
                    );
                    let bounds = state.canvas_controls.borrow()["node-intake"].bounds.get();
                    // The existing inset canvas probe excludes the 1 DIP border.
                    assert_eq!(
                        bounds.size.height + px(2.),
                        px(if comfortable { 36. } else { 32. })
                    );
                    eprintln!(
                        "Appearance {viewport:?} {locale:?} dark={dark} comfortable={comfortable} {bounds:?} scroll={:?}",
                        state.scroll.offset()
                    );
                    press(window, cx, &["enter", "tab", "space", "escape"]);
                    assert!(gear.is_focused(window));
                    assert_eq!(studio.read(cx).locale, locale);
                    assert_eq!(before, snapshot(cx));
                }
            }
        }
    }
    window.focus(&studio.read(cx).library_trigger.clone(), cx);
    press(window, cx, &["enter"]);
    assert!(!studio.read(cx).show_panel(super::Panel::Actions, window));
    window.focus(&gear, cx);
    // The final configuration is English, light and compact.
    press(
        window,
        cx,
        &[
            "enter",
            "tab",
            "space",
            "shift-tab",
            "shift-tab",
            "shift-tab",
            "enter",
        ],
    );
    assert!(gear.is_focused(window) && studio.read(cx).settings.is_none());
    assert_eq!(studio.read(cx).locale, Locale::En);
    window.resize(original);
    window.bounds_changed(cx);
    window.focus(&studio.read(cx).focus.clone(), cx);
}

fn exercise_library(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    let focus = studio.read(cx).library_search.focus_handle(cx);
    let before = draft(studio, cx).workflow_bytes();
    exercise_library_drag(studio, window, cx);
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    let selected = draft(studio, cx).selected.clone();
    let revision = draft(studio, cx).document().revision();
    let target = draft(studio, cx).target_after_selection();
    window.focus(&focus, cx);
    press(window, cx, &["w", "a", "i", "t", "enter"]);
    assert!(studio.read(cx).picker.is_none());
    assert_eq!(studio.read(cx).library_search.value(cx), "wait");
    assert!(
        studio
            .read(cx)
            .library_results(cx)
            .iter()
            .all(|entry| !entry.can_insert())
    );
    press(
        window,
        cx,
        &[
            "ctrl-a", "g", "h", "i", "space", "n", "h", "a", "t", "ctrl-a",
        ],
    );
    assert_eq!(studio.read(cx).library_results(cx)[0].id, super::LOG.id);
    let selection = studio.read(cx).library_search.selection(cx);
    assert_eq!(selection, Some((0, 8)));
    apply_other_language(studio, window, cx);
    assert_eq!(studio.read(cx).library_search.value(cx), "ghi nhat");
    assert_eq!(studio.read(cx).library_search.selection(cx), selection);
    assert_eq!(draft(studio, cx).selected, selected);
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    window.focus(&focus, cx);
    press(window, cx, &["enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(!picker.searching());
    assert_eq!(picker.target.key(), target.key());
    press(window, cx, &["escape"]);
    assert!(focus.is_focused(window));
    press(window, cx, &["tab", "space"]);
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().target.key(),
        target.key()
    );
    press(window, cx, &["escape", "shift-tab"]);
    assert!(focus.is_focused(window));
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    press(
        window,
        cx,
        &["ctrl-a", "l", "o", "g", "enter", "z", "enter"],
    );
    assert_eq!(draft(studio, cx).document().revision(), revision + 1);
    assert_eq!(node_detail(draft(studio, cx).selected_node().unwrap()), "z");
    window.focus(&studio.read(cx).focus.clone(), cx);
    press(window, cx, &["ctrl-z"]);
    assert_eq!(draft(studio, cx).document().revision(), revision + 2);
    assert!(!draft(studio, cx).editor().can_undo());
    studio.update(cx, |this, cx| this.add_library_result(revision, window, cx));
    assert!(studio.read(cx).error && studio.read(cx).picker.is_none());
}

fn exercise_library_drag(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    press(window, cx, &["alt-3"]);
    window.refresh();
    window.draw(cx).clear(cx);
    let state = studio.read(cx);
    let slot = draft(studio, cx).target_after_selection();
    let target = state.canvas_controls.borrow()[&slot.key()]
        .bounds
        .get()
        .center();
    assert!(state.scroll.bounds().contains(&target));
    let button = MouseButton::Left;
    // GPUI records child bounds before applying the Library scroll offset.
    // Use the visible row centers for both the action and the inert control.
    let list = &state.library_scroll;
    let row_center = |index| list.bounds_for_item(index).unwrap().center() + list.offset();
    let entries = state.library_results(cx);
    let painted_row = |id, version, insertable| {
        let mut index = 0;
        for group in entries.chunk_by(|left, right| left.group == right.group) {
            index += 1; // The actual Library paints a heading before each group.
            for entry in group {
                if (entry.id, entry.version) == (id, version) {
                    assert_eq!(entry.can_insert(), insertable);
                    return row_center(index);
                }
                index += 1;
            }
        }
        panic!("missing Library row for {id}@{version}");
    };
    let start = painted_row(super::LOG.id, super::LOG.version, true);
    let metadata = painted_row("desktop.wait", 1, false);
    assert!(list.bounds().contains(&start) && list.bounds().contains(&metadata));
    let redraw = |window: &mut Window, cx: &mut App| {
        window.refresh();
        window.draw(cx).clear(cx);
    };
    // A metadata-only row has neither a click command nor a drag source.
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: metadata,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    redraw(window, cx);
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: metadata + point(px(12.), px(0.)),
            pressed_button: Some(button),
            ..Default::default()
        }),
        cx,
    );
    assert!(!cx.has_active_drag());
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: metadata,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    assert!(studio.read(cx).picker.is_none());
    for cancel in [true, false] {
        redraw(window, cx);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button,
                position: start,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        for position in [start + point(px(12.), px(0.)), target] {
            redraw(window, cx);
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    pressed_button: Some(button),
                    ..Default::default()
                }),
                cx,
            );
        }
        assert!(cx.has_active_drag());
        assert!(studio.read(cx).picker.is_none());
        if cancel {
            press(window, cx, &["escape"]);
            assert!(!cx.has_active_drag());
        }
        redraw(window, cx);
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button,
                position: target,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        assert!(!cx.has_active_drag());
        // Linux GPUI headless windows are always inactive. An unattended
        // mouse release must never open the picker, even over a valid slot.
        assert!(!window.is_window_active());
        assert!(studio.read(cx).picker.is_none());
    }

    // Separately exercise the same slot validation used after an active drop.
    let key = slot.key();
    let revision = draft(studio, cx).document().revision();
    studio.update(cx, |this, cx| {
        this.configure_library_entry(&super::LOG, revision, slot, window, cx)
    });
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(!picker.searching());
    assert_eq!(picker.target.key(), key);
    press(window, cx, &["escape"]);
}

fn exercise_file_reads(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_editor::{Action, Input, Node};
    studio.update(cx, |this, cx| {
        this.document = super::Document::Editable(Box::new(Draft::sample()));
        this.locale = super::Locale::Vi;
        window.focus(&this.focus, cx);
        cx.notify();
    });
    let before = draft(studio, cx).workflow_bytes();
    press(
        window,
        cx,
        &[
            "a", "c", "h", "e", "c", "k", "s", "u", "m", "enter", "enter",
        ],
    );
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.error, Some("Nhập đường dẫn tệp."));
    press(window, cx, &["x", "enter"]);
    assert_eq!(
        studio.read(cx).picker.as_ref().unwrap().error,
        Some("Chọn biến đích kiểu Text.")
    );
    press(window, cx, &["escape"]);
    assert_eq!(draft(studio, cx).workflow_bytes(), before);
    for (query, action, key) in [
        (
            &["c", "h", "e", "c", "k", "s", "u", "m"][..],
            "file.checksum",
            "sha256",
        ),
        (&["e", "x", "i", "s", "t", "s"][..], "file.exists", "exists"),
        (&["r", "e", "a", "d"][..], "file.read_text", "text"),
        (&["c", "s", "v"][..], "csv.read", "table"),
    ] {
        press(window, cx, &["a"]);
        press(window, cx, query);
        press(window, cx, &["enter", "x", "tab"]);
        if key == "table" {
            press(window, cx, &["tab", "tab"]);
        } else if key == "text" {
            press(window, cx, &["tab"]);
        }
        press(window, cx, &["space", "tab", "tab", "enter", "alt-3"]);
        let d = draft(studio, cx);
        assert_eq!(d.editor().undo_depth(), 1);
        let Node::Action {
            action: step @ Action::Catalog(node),
            ..
        } = d.selected_node().unwrap()
        else {
            panic!()
        };
        assert_eq!(step.id(), action);
        assert_eq!(node.bindings().inputs["path"], Input::FilePath("x".into()));
        assert_eq!(node.bindings().inputs.len(), 1);
        let destination = if key == "exists" {
            "file_exists"
        } else if key == "table" {
            "csv_rows"
        } else {
            "file_result"
        };
        assert_eq!(node.bindings().outputs[key].as_str(), destination);
        assert_eq!(
            super::execution_status(step, super::Locale::En),
            "Unsupported"
        );
        let focus = studio.read(cx).file_focus[0].clone();
        window.focus(&focus, cx);
        press(window, cx, &["enter", "ctrl-a", "z", "enter"]);
        assert_eq!(draft(studio, cx).editor().undo_depth(), 2);
        press(window, cx, &["alt-1", "ctrl-z"]);
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = draft(studio, cx).selected_node().unwrap()
        else {
            panic!()
        };
        assert_eq!(node.bindings().inputs["path"], Input::FilePath("x".into()));
        press(window, cx, &["ctrl-z"]);
        assert!(!draft(studio, cx).is_dirty());
    }
}

fn exercise_file_variables(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_editor::{Action, Id, Input, Node};
    let original = draft(studio, cx).document().clone();
    let focus = studio.read(cx).library_search.focus_handle(cx);
    window.focus(&focus, cx);
    press(
        window,
        cx,
        &[
            "ctrl-a", "r", "e", "a", "d", "space", "t", "e", "x", "t", "space", "f", "i", "l", "e",
        ],
    );
    // The broader "read" also matches the new Environment offer. Bind this
    // keyboard journey to the exact File Read row before opening its form.
    assert_eq!(
        studio
            .read(cx)
            .library_results(cx)
            .into_iter()
            .find(|entry| entry.can_insert())
            .map(|entry| (entry.id, entry.version)),
        Some(("file.read_text", 1))
    );
    press(window, cx, &["enter"]);
    assert!(matches!(
        studio.read(cx).picker.as_ref().unwrap().phase,
        super::Phase::Bindings(_)
    ));
    // Cycle each input from literal to its sole type-compatible input variable.
    // The destination cycles past the local variable to the declared output.
    press(
        window,
        cx,
        &[
            "tab", "space", "tab", "tab", "space", "tab", "space", "space", "tab", "tab", "enter",
        ],
    );
    let current = draft(studio, cx);
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = current.selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(
        node.bindings().inputs["path"],
        Input::Variable(Id::new("path_in").unwrap())
    );
    assert_eq!(
        node.bindings().inputs["encoding"],
        Input::Variable(Id::new("encoding_in").unwrap())
    );
    assert_eq!(node.bindings().outputs["text"].as_str(), "out");
    let saved = current.workflow_bytes();
    let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
        lensweft_editor::workflow::decode(&saved).unwrap()
    else {
        panic!()
    };
    assert_eq!(reopened.editor().document(), current.document());
    // The local and output share a display name. Rebind by stable ID and undo once.
    let output_focus = studio.read(cx).file_focus[2].clone();
    window.focus(&output_focus, cx);
    press(
        window,
        cx,
        &["enter", "space", "space", "tab", "tab", "enter"],
    );
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft(studio, cx).selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(node.bindings().outputs["text"].as_str(), "dest");
    press(window, cx, &["ctrl-z"]);
    assert_eq!(
        draft(studio, cx).document().body(),
        reopened.editor().document().body()
    );
    let focus = studio.read(cx).file_focus[1].clone();
    window.focus(&focus, cx);
    press(
        window,
        cx,
        &["enter", "space", "shift-tab", "u", "t", "f", "enter"],
    );
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft(studio, cx).selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(
        node.bindings().inputs["encoding"],
        Input::Text("utf".into())
    );
    press(window, cx, &["ctrl-z", "ctrl-z"]);
    assert_eq!(draft(studio, cx).document().body(), original.body());
    assert!(!draft(studio, cx).is_dirty());
}

fn exercise_csv_variables(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_editor::{Action, Id, Input, Node, Orientation};

    let before = draft(studio, cx).document().clone();
    window.focus(&studio.read(cx).library_search.focus_handle(cx), cx);
    press(window, cx, &["ctrl-a", "c", "s", "v", "enter"]);
    // All three inputs have both literal and variable controls. Check both
    // ends of the scroll area before changing any bindings.
    for (key, field) in [("tab", 3), ("shift-tab", 0)] {
        press(window, cx, &[key; 6]);
        window.refresh();
        window.draw(cx).clear(cx);
        let super::Phase::Bindings(form) = &studio.read(cx).picker.as_ref().unwrap().phase else {
            panic!()
        };
        assert!(form.controls(cx)[if field == 3 { 6 } else { 0 }].is_focused(window));
        let viewport = form.scroll.bounds();
        let bounds = form.scroll.bounds_for_item(field + 2).unwrap();
        let y = form.scroll.offset().y;
        assert!(
            bounds.top() + y >= viewport.top() && bounds.bottom() + y <= viewport.bottom(),
            "{field} {bounds:?} at {y:?} outside {viewport:?}"
        );
    }
    // Choose the path input, set literal delimiter, select encoding input.
    press(
        window,
        cx,
        &[
            "tab", "space", "tab", ";", "tab", "tab", "tab", "space", "tab",
        ],
    );
    // Skip the local table in favor of the identically named output.
    press(window, cx, &["space", "space", "tab", "tab", "enter"]);
    // The picker returns to LibraryQuery, which owns keyboard input until Tab.
    assert!(
        studio
            .read(cx)
            .library_search
            .focus_handle(cx)
            .is_focused(window)
    );
    press(window, cx, &["tab", "alt-3"]);
    let d = draft(studio, cx);
    assert!(d.view == View::Steps);
    assert_eq!(d.editor().undo_depth(), 1);
    let selected = d.selected.clone();
    let Node::Action {
        action: step @ Action::Catalog(node),
        ..
    } = d.selected_node().unwrap()
    else {
        panic!("expected CSV action");
    };
    assert_eq!((step.id(), step.version()), ("csv.read", 1));
    assert_eq!(
        super::execution_status(step, super::Locale::En),
        "Unsupported"
    );
    let bindings = node.bindings();
    assert_eq!(
        bindings.inputs["path"],
        Input::Variable(Id::new("path_in").unwrap())
    );
    assert_eq!(bindings.inputs["delimiter"], Input::Text(";".into()));
    assert_eq!(
        bindings.inputs["encoding"],
        Input::Variable(Id::new("encoding_in").unwrap())
    );
    assert_eq!(bindings.outputs["table"].as_str(), "output_rows");
    let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
        lensweft_editor::workflow::decode(&d.workflow_bytes()).unwrap()
    else {
        panic!("expected editable CSV workflow")
    };
    assert_eq!(reopened.editor().document(), d.document());

    press(window, cx, &["alt-2"]);
    assert_eq!(
        draft(studio, cx).editor().orientation(),
        Orientation::Horizontal
    );
    assert_eq!(draft(studio, cx).selected, selected);
    let output = studio.read(cx).file_focus[3].clone();
    window.focus(&output, cx);
    press(
        window,
        cx,
        &["enter", "space", "space", "tab", "tab", "enter"],
    );
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = draft(studio, cx).selected_node().unwrap()
    else {
        panic!()
    };
    assert_eq!(node.bindings().outputs["table"].as_str(), "local_rows");
    press(window, cx, &["alt-1", "ctrl-z"]);
    let d = draft(studio, cx);
    assert_eq!(d.editor().orientation(), Orientation::Vertical);
    assert_eq!(d.document().body(), reopened.editor().document().body());
    press(window, cx, &["ctrl-z"]);
    assert_eq!(draft(studio, cx).document().body(), before.body());
    assert!(!draft(studio, cx).is_dirty());
}

fn exercise_condition(studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    use lensweft_editor::{Id, Node};
    studio.update(cx, |s, cx| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("intake_valid").unwrap());
        window.focus(&s.condition_focus, cx);
        cx.notify();
    });
    window.refresh();
    window.draw(cx).clear(cx);
    press(window, cx, &["space"]);
    assert!(matches!(
        draft(studio, cx).selected_node(),
        Some(Node::If {
            condition: false,
            ..
        })
    ));
    assert_eq!(draft(studio, cx).editor().undo_depth(), 1);
    press(window, cx, &["alt-3", "ctrl-z"]);
    assert!(matches!(
        draft(studio, cx).document().body().get(1),
        Some(Node::If {
            condition: true,
            ..
        })
    ));
    assert!(!draft(studio, cx).is_dirty());
}

#[gpui::test]
fn campaign_designer_undo_duplicate_keeps_current_branch_for_next_insert(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("alt-3 home down right");
    cx.run_until_parked();
    let original = cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "accepted");
        assert!(
            s.canvas_controls.borrow()["node-accepted"]
                .focus
                .is_focused(w)
        );
        assert_eq!(draft.editor().undo_depth(), 0);
        draft.document().clone()
    });

    cx.simulate_resize(size(px(352.), px(320.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-d");
    cx.run_until_parked();
    let copied = cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let copied = draft.selected.as_ref().unwrap();
        assert_ne!(copied.as_str(), "accepted");
        assert!(
            s.canvas_controls.borrow()[&format!("node-{}", copied.as_str())]
                .focus
                .is_focused(w)
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        copied.clone()
    });

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (selected, source_focused) = cx.update(|w, c| {
        let s = studio.read(c);
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body(), original.body());
        assert_eq!(d.document().variables(), original.variables());
        assert_eq!(d.document().id(), original.id());
        assert_eq!(d.editor().undo_depth(), 0);
        assert!(!d.is_dirty());
        assert!(
            !s.canvas_controls
                .borrow()
                .contains_key(&format!("node-{}", copied.as_str()))
        );
        let source_focused = s.canvas_controls.borrow()["node-accepted"]
            .focus
            .is_focused(w);
        eprintln!(
            "undo duplicate selected={:?} source_focused={source_focused} root_focused={}",
            d.selected,
            s.focus.is_focused(w)
        );
        (d.selected.clone(), source_focused)
    });

    // No edit until explicit confirmation. Inspect the actual next insertion
    // slot so wrong branch is caught independently of the focus ring.
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    let target = studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().target.key());
    eprintln!("post-undo Add Action actual target={target}");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(s.picker.is_none() && !d.is_dirty());
        assert_eq!(d.editor().undo_depth(), 0);
        assert_eq!(d.document().body(), original.body());
    });

    assert_eq!(selected.as_ref().map(|id| id.as_str()), Some("accepted"));
    assert!(
        source_focused,
        "Ctrl+Z must return focus to the surviving source"
    );
    assert_eq!(target, "insert/intake_valid/then/accepted");
}

#[gpui::test]
fn branch_duplicate_undo_does_not_choose_between_surviving_siblings(cx: &mut gpui::TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("alt-3 home down right ctrl-d");
    cx.run_until_parked();
    let first_document = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_ne!(draft.selected.as_ref().unwrap().as_str(), "accepted");
        draft.document().clone()
    });
    cx.simulate_keystrokes("ctrl-d");
    cx.run_until_parked();
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        2
    );
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().body(), first_document.body());
        assert_eq!(draft.document().variables(), first_document.variables());
        assert_eq!(draft.editor().undo_depth(), 1);
        assert!(draft.selected.is_none());
        assert!(s.focus.is_focused(w));
    });
}

#[gpui::test]
fn branch_duplicate_undo_preserves_a_different_live_selection(cx: &mut gpui::TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.simulate_keystrokes("alt-3 home down right ctrl-d");
    cx.run_until_parked();
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        1
    );
    cx.simulate_keystrokes("home ctrl-z");
    cx.run_until_parked();
    cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "intake");
        assert!(
            s.canvas_controls.borrow()["node-intake"]
                .focus
                .is_focused(w)
        );
    });
}
