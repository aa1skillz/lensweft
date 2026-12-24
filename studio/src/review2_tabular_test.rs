//! Independent review: keyboard ownership and unsaved choices of table forms.
use super::*;
use crate::studio::table_form::presses;

fn define_columns(cx: &mut VisualTestContext, captions: &[&str]) {
    click(cx, "define-columns-source");
    for caption in captions {
        click(cx, "schema-add");
        cx.simulate_input(caption);
        settle(cx);
    }
    click(cx, "schema-apply");
    exit(cx);
}

fn choose(cx: &mut VisualTestContext, id: &str, offer: &'static str) {
    picker(cx);
    cx.simulate_input(id);
    settle(cx);
    click(cx, offer);
}

#[gpui::test]
fn reopening_a_one_column_deduplicate_keeps_the_keyboard_in_the_form(app: &mut TestAppContext) {
    let (studio, cx) = fixture(app, Locale::En);
    define_columns(cx, &["Only"]);
    choose(cx, "data.deduplicate", "picker-deduplicate-authorized");
    for control in [
        "native-grouping-add-key",
        "native-grouping-result",
        "native-grouping-duplicates",
        "native-grouping-submit",
        "native-grouping-submit",
    ] {
        click(cx, control);
    }
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-alt-b");
        settle(cx);
    }
    click(cx, "saved-table-edit");
    assert!(cx.debug_bounds("native-grouping-form").is_some());
    let owned = cx.update(|w, c| w.focused(c).is_some_and(|focus| focus.is_rendered(w)));
    cx.simulate_keystrokes("escape");
    settle(cx);
    let closed = studio.read_with(cx, |s, _| s.picker.is_none());
    assert!(
        owned,
        "FOCUS_LOST_ON_REOPEN: no painted control has focus; Escape closed the form: {closed}"
    );
}

#[gpui::test]
fn closing_the_window_asks_before_dropping_a_saved_step_edit(app: &mut TestAppContext) {
    let group = [
        "native-grouping-add-key",
        "native-grouping-result",
        "native-grouping-submit",
        "native-grouping-submit",
        "native-grouping-remove-key",
    ];
    for (id, offer) in [
        ("data.group", "picker-group-authorized"),
        ("data.sort", "picker-sort-authorized"),
    ] {
        let (studio, cx) = fixture(app, Locale::En);
        define_columns(cx, &["Alpha", "Beta"]);
        choose(cx, id, offer);
        let [add, output, stage, apply, remove] = group;
        if id == "data.group" {
            click(cx, add);
            click(cx, output);
            let alias = cx.debug_bounds("native-grouping-alias").unwrap();
            cx.simulate_click(
                gpui::point(alias.center().x, alias.bottom() - px(10.)),
                Modifiers::default(),
            );
            cx.simulate_input("Count");
            settle(cx);
            click(cx, stage);
            click(cx, apply);
        } else {
            presses::first_key(&studio, cx, 0, 0);
            assert_eq!(presses::apply(&studio, cx), None);
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("table.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        settle(cx);
        if cx.debug_bounds("properties-scroll").is_none() {
            cx.simulate_keystrokes("ctrl-alt-b");
            settle(cx);
        }
        click(cx, "saved-table-edit");
        if id == "data.group" {
            click(cx, remove);
        } else {
            presses::press(cx, "sort-0-remove");
        }
        studio.read_with(cx, |s, _| {
            assert!(s.picker.is_some() && !s.document.editable().unwrap().is_dirty());
        });
        assert!(!cx.simulate_close(), "CLOSED_WITHOUT_ASKING: {id}");
        assert!(cx.has_pending_prompt());
    }
}
