use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::Rc,
};

use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Bounds, Entity, Keystroke, Window, WindowBounds,
    WindowOptions, point, px, size,
};

use super::{Studio, bind_keys};
use crate::model::{Draft, View, node_detail};

#[test]
fn keyboard_cancel_in_steps_preserves_flowchart_insertion_for_one_undo() {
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
                            exercise_keyboard_sequence(&studio, window, cx);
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
    assert_eq!(picker.input.read(cx).value(), "browser/navigation");
    assert_eq!(
        picker.filter.results(picker.input.read(cx).value()).len(),
        4
    );
    assert!(picker.available(cx).is_none());
    press(window, cx, &["x", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(
        picker
            .filter
            .results(picker.input.read(cx).value())
            .is_empty()
    );
    press(window, cx, &["escape"]);
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());

    press(window, cx, &["a", "w", "a", "i", "t", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert!(picker.searching());
    assert!(picker.available(cx).is_none());
    assert_eq!(
        picker.filter.results(picker.input.read(cx).value()).len(),
        2
    );
    press(window, cx, &["tab", "enter", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(
        picker.filter.results(picker.input.read(cx).value())[0].id,
        "desktop.wait"
    );
    press(window, cx, &["tab", "space", "shift-tab", "enter"]);
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.filter.group_name(), "Tự động hóa trình duyệt");
    assert_eq!(
        picker.filter.results(picker.input.read(cx).value())[0].id,
        "browser.wait"
    );
    press(window, cx, &["shift-tab", "enter"]);
    assert!(studio.read(cx).picker.as_ref().unwrap().searching());
    press(window, cx, &["escape"]);
    assert!(studio.read(cx).picker.is_none());
    assert_eq!(draft(studio, cx).document(), &original);
    assert!(!draft(studio, cx).editor().can_undo());

    // Tab to group and language, switch both without losing the query.
    press(
        window,
        cx,
        &["a", "g", "h", "i", "tab", "enter", "tab", "enter"],
    );
    let picker = studio.read(cx).picker.as_ref().unwrap();
    assert_eq!(picker.filter.locale, super::Locale::Vi);
    assert_eq!(picker.filter.group_name(), "Hệ thống và tương tác");
    assert_eq!(picker.input.read(cx).value(), "ghi");
    press(window, cx, &["tab", "enter"]);
    let super::Phase::Configure(entry) = studio.read(cx).picker.as_ref().unwrap().phase else {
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
    assert_eq!(picker.input.read(cx).value(), "y");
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

    press(window, cx, &["ctrl-z"]);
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
