//! Independent review: keyboard ownership and unsaved choices of table forms.
use super::*;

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
fn closing_the_window_asks_before_dropping_an_open_table_form(app: &mut TestAppContext) {
    for (id, offer, add) in [
        (
            "data.group",
            "picker-group-authorized",
            "native-grouping-add-key",
        ),
        ("data.sort", "picker-sort-authorized", "sort-picker-add-key"),
    ] {
        let (studio, cx) = fixture(app, Locale::En);
        define_columns(cx, &["Alpha", "Beta"]);
        choose(cx, id, offer);
        click(cx, add);
        let closes = studio.update_in(cx, |s, w, c| {
            assert!(!s.document.editable().unwrap().is_dirty());
            s.should_close(w, c)
        });
        assert!(!closes, "CLOSED_WITHOUT_ASKING: {id}");
        assert!(cx.has_pending_prompt());
    }
}
