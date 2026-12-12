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

    press(window, cx, &["a", "x", "enter"]);
    let after_insert = draft(studio, cx);
    let committed = after_insert.document().clone();
    let inserted = after_insert
        .selected
        .clone()
        .expect("inserted node selected");
    assert_eq!(committed.revision(), original.revision() + 1);
    assert_eq!(node_detail(after_insert.selected_node().unwrap()), "x");
    assert!(after_insert.editor().can_undo());

    press(window, cx, &["alt-3", "a", "y"]);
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
}

fn press(window: &mut Window, cx: &mut App, keys: &[&'static str]) {
    for key in keys {
        // Update the dispatch tree and text input after a view or picker changes.
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
            "{key}"
        );
    }
}
