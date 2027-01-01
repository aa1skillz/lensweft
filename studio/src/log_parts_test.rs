use super::*;
use gpui::{ClipboardItem, EntityInputHandler, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }
}

fn mount(
    app: &mut TestAppContext,
    variables: Value,
    body: Value,
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    let wire = json!({
        "schema_version":1,"workflow_id":"log-review","name":"Log review","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},"variables":variables,"body":body
    });
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable workflow");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        if !s.show_panel(Panel::Actions, w) {
            s.toggle_panel(Panel::Actions, w, c);
        }
    });
    draw(cx);
    (studio, cx)
}

fn click(cx: &mut VisualTestContext, key: &'static str) {
    let at = cx.debug_bounds(key).expect(key).center();
    cx.simulate_click(at, Default::default());
    draw(cx);
}

fn filter_library_to_log(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| w.focus(&s.library_search.focus_handle(c), c));
    draw(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("log");
    draw(cx);
}

fn drag_log_to_canvas(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    filter_library_to_log(studio, cx);
    let (start, drop) = studio.read_with(cx, |s, c| {
        let draft = s.document.editable().unwrap();
        assert!(draft.view == View::Flowchart);
        let key = draft.target_after_selection().key();
        let target = s.canvas_controls.borrow()[&key].bounds.get().center();
        assert!(s.scroll.bounds().contains(&target));
        let rows = s.library_results(c);
        let mut index = 0;
        let mut log = None;
        for group in rows.chunk_by(|a, b| a.group == b.group) {
            index += 1;
            for entry in group {
                if (entry.id, entry.version) == (LOG.id, LOG.version) {
                    let list = &s.library_scroll;
                    let center = list.bounds_for_item(index).unwrap().center() + list.offset();
                    assert!(list.bounds().contains(&center));
                    log = Some(center);
                }
                index += 1;
            }
        }
        (log.expect("Log message Library row"), target)
    });
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    for point in [start + point(px(12.), px(0.)), drop] {
        draw(cx);
        cx.simulate_mouse_move(point, MouseButton::Left, Default::default());
    }
    cx.update(|_, c| assert!(c.has_active_drag()));
    draw(cx);
    cx.simulate_mouse_up(drop, MouseButton::Left, Default::default());
    draw(cx);
    cx.update(|w, c| {
        assert!(w.is_window_active());
        assert!(!c.has_active_drag());
        let picker = studio.read(c).picker.as_ref().expect("drag opened Log Add");
        assert!(matches!(&picker.phase, Phase::Configure(entry, _) if entry.id == LOG.id));
        assert!(picker.phase.focus_handle(c).is_focused(w));
    });
}

fn assert_open_by_field(cx: &mut VisualTestContext) {
    let list = cx
        .debug_bounds("log-data-list")
        .expect("data picker painted");
    let field = cx
        .debug_bounds("log-text-slot")
        .expect("typed field painted");
    let viewport = cx.update(|w, _| w.viewport_size());
    assert!(
        list.top() >= px(0.) && list.bottom() <= viewport.height,
        "{list:?}"
    );
    assert!(
        list.left() >= px(0.) && list.right() <= viewport.width,
        "{list:?}"
    );
    assert!(list.size.height >= px(metrics::BUTTON), "{list:?}");
    assert!(!list.intersects(&field), "{list:?} covers {field:?}");
    assert!(list.left() <= field.right() && list.right() >= field.left());
    let gap = (list.top() - field.bottom()).max(field.top() - list.bottom());
    assert!(gap <= px(8.), "picker is {gap:?} from the text field");
}

fn assert_picker_below(cx: &mut VisualTestContext, body: &'static str, controls: &[&'static str]) {
    assert_open_by_field(cx);
    let field = cx.debug_bounds("log-text-slot").unwrap();
    let list = cx.debug_bounds("log-data-list").unwrap();
    assert!(list.top() >= field.bottom());
    let body = cx.debug_bounds(body).expect(body);
    for child in [field, list] {
        assert!(
            child.is_contained_within(&body),
            "Log form body {body:?} clips {child:?}"
        );
    }
    let viewport = cx.update(|w, _| Bounds::new(point(px(0.), px(0.)), w.viewport_size()));
    for &key in controls {
        let control = cx.debug_bounds(key).expect(key);
        let clip = if matches!(key, "cancel-insert" | "commit-insert") {
            viewport
        } else {
            body
        };
        assert!(
            control.is_contained_within(&clip),
            "{key} at {control:?} clipped by {clip:?}"
        );
        assert!(
            !list.intersects(&control),
            "picker {list:?} covers {key} at {control:?}"
        );
    }
}

fn saved_snapshot(studio: &Entity<Studio>, cx: &VisualTestContext) -> (Vec<u8>, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.editor().undo_depth())
    })
}

fn log_on_card(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let at = studio.read_with(cx, |s, _| {
        let id = s.document.editable().unwrap().selected.as_ref().unwrap();
        s.canvas_controls.borrow()[&format!("node-{}", id.as_str())]
            .bounds
            .get()
            .center()
    });
    cx.simulate_click(at, Default::default());
    draw(cx);
    // Edit is the first enabled command in the actual selected card menu.
    cx.simulate_keystrokes("shift-f10 home enter");
    draw(cx);
    cx.update(|w, c| {
        let edit = studio
            .read(c)
            .property
            .as_ref()
            .expect("Edit opens the message");
        assert!(edit.input.focus_handle(c).is_focused(w));
    });
}

#[gpui::test]
fn log_brace_drag_empty_keeps_literal_and_shows_no_data(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([]), json!([]));
    let before = saved_snapshot(&studio, cx);
    drag_log_to_canvas(&studio, cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    // Model the platform event from Shift+[ with its committed character.
    cx.simulate_keystrokes("shift-[->{");
    draw(cx);
    assert_picker_below(
        cx,
        "log-add-fields",
        &["log-add-message-label", "cancel-insert", "commit-insert"],
    );
    assert!(cx.debug_bounds("log-data-empty").is_some());
    assert!(
        cx.update(|w, _| w.debug_a11y_tree_json().unwrap())
            .contains("No data available here")
    );
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(saved_snapshot(&studio, cx), before);
    cx.simulate_keystrokes("escape");
    cx.simulate_input("literal}");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(saved_snapshot(&studio, cx).1, before.1 + 1);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.message_target().unwrap().1, "{literal}");
    });
}

#[gpui::test]
fn log_brace_drag_add_card_edit_and_properties_repeat_typed_values(app: &mut TestAppContext) {
    let variables = json!([
        {"id":"team","name":"Team","type":"Text","scope":"input"},
        {"id":"flag","name":"Ready","type":"Boolean","scope":"input"},
        {"id":"table","name":"Orders","type":"DataTable","scope":"input"}
    ]);
    let (studio, cx) = mount(app, variables, json!([]));
    let before = saved_snapshot(&studio, cx);
    drag_log_to_canvas(&studio, cx);
    cx.simulate_input("Hi {");
    draw(cx);
    assert_picker_below(
        cx,
        "log-add-fields",
        &["log-add-message-label", "cancel-insert"],
    );
    for choice in ["log-choice-0", "log-choice-1", "log-choice-2"] {
        assert!(cx.debug_bounds(choice).is_some());
    }
    cx.simulate_input("nothing");
    draw(cx);
    assert_open_by_field(cx);
    assert!(cx.debug_bounds("log-data-empty").is_some());
    assert!(
        cx.update(|w, _| w.debug_a11y_tree_json().unwrap())
            .contains("No matching data")
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Hi  tail");
    cx.simulate_keystrokes("home right right right");
    cx.simulate_input("{tE");
    draw(cx);
    assert_open_by_field(cx);
    assert!(cx.debug_bounds("log-choice-0").is_some());
    assert!(cx.debug_bounds("log-choice-1").is_none());
    assert!(cx.debug_bounds("log-choice-2").is_none());
    cx.simulate_keystrokes("enter");
    cx.simulate_input(" / {Team");
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    assert_picker_below(
        cx,
        "log-add-fields",
        &[
            "log-chip-0",
            "log-insert-0",
            "cancel-insert",
            "commit-insert",
        ],
    );
    // A mouse choice and a keyboard choice can refer to the same variable.
    click(cx, "log-choice-0");
    cx.simulate_resize(size(px(1440.), px(900.)));
    draw(cx);
    cx.simulate_input("? {Ready");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(saved_snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let inserted = saved_snapshot(&studio, cx);
    assert_eq!(inserted.1, before.1 + 1);

    log_on_card(&studio, cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    cx.simulate_keystrokes("end");
    cx.simulate_input(" · {Orders");
    draw(cx);
    assert_picker_below(
        cx,
        "properties-scroll",
        &[
            "log-chip-0",
            "log-chip-1",
            "log-chip-2",
            "log-insert-0",
            "cancel-message",
            "apply-message",
        ],
    );
    // The head says which step it is, and does not scroll away.
    let head = cx.debug_bounds("properties-head").unwrap();
    assert!(head.bottom() <= cx.debug_bounds("properties-scroll").unwrap().top());
    assert!(cx.debug_bounds("log-choice-2").is_some());
    click(cx, "log-choice-2");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let edited = saved_snapshot(&studio, cx);
    assert_eq!(edited.1, inserted.1 + 1);
    studio.read_with(cx, |s, _| {
        use Part::{Boolean, Literal, RowCount, Text};
        let draft = s.document.editable().unwrap();
        assert_eq!(
            saved(draft).unwrap(),
            &[
                Literal("Hi ".into()),
                Text(Id::new("team").unwrap()),
                Literal(" / ".into()),
                Text(Id::new("team").unwrap()),
                Literal("? ".into()),
                Boolean(Id::new("flag").unwrap()),
                Literal(" tail · ".into()),
                RowCount(Id::new("table").unwrap()),
            ]
        );
    });

    cx.simulate_resize(size(px(1440.), px(900.)));
    draw(cx);
    click(cx, "edit-message");
    cx.simulate_keystrokes("shift-[->{");
    cx.simulate_input("Team");
    draw(cx);
    assert_open_by_field(cx);
    assert!(cx.debug_bounds("log-choice-0").is_some());
    cx.simulate_keystrokes("escape escape");
    draw(cx);
    assert_eq!(saved_snapshot(&studio, cx), edited);
}

fn mount_long_log_add(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    let variables = json!([
        {"id":"team","name":"Team","type":"Text","scope":"input"},
        {"id":"flag","name":"Ready","type":"Boolean","scope":"input"},
        {"id":"table","name":"Orders","type":"DataTable","scope":"input"},
        {"id":"count","name":"Count","type":"Integer","scope":"input"}
    ]);
    let (studio, cx) = mount(app, variables, json!([]));
    drag_log_to_canvas(&studio, cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    for _ in 0..6 {
        cx.simulate_input("Prepare the review data before composing this message ");
        cx.simulate_input("{team");
        draw(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
    }
    (studio, cx)
}

fn mount_wrapped_log_add(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = mount(
        app,
        json!([{"id":"team","name":"Team","type":"Text","scope":"input"}]),
        json!([]),
    );
    drag_log_to_canvas(&studio, cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    for literal in [
        "Prepare the review data before composing this message, and send it to everybody who asked for it ".to_owned(),
        "W".repeat(240),
    ] {
        cx.simulate_input(&literal);
        cx.simulate_input("{team");
        draw(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
    }
    (studio, cx)
}

#[gpui::test]
fn log_brace_compact_inactive_literals_wrap_and_reopen_in_full(app: &mut TestAppContext) {
    let (studio, cx) = mount_wrapped_log_add(app);
    let before = saved_snapshot(&studio, cx);
    let field = cx.debug_bounds("mixed-log-field").unwrap();
    for (word, label) in [
        ("log-word-0", "log-word-label-0"),
        ("log-word-1", "log-word-label-1"),
    ] {
        let word = cx.debug_bounds(word).unwrap();
        let label = cx.debug_bounds(label).unwrap();
        assert!(word.is_contained_within(&field), "{word:?} in {field:?}");
        assert!(label.is_contained_within(&word), "{label:?} in {word:?}");
        assert!(label.size.height > px(metrics::BODY_LINE), "{label:?}");
        assert!(
            label.size.height <= px(3. * metrics::BODY_LINE),
            "{label:?}"
        );
    }
    assert!(cx.debug_bounds("log-chip-0").is_some());
    assert!(cx.debug_bounds("log-chip-1").is_some());

    click(cx, "log-word-1");
    cx.update(|window, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Configure(_, form) = &picker.phase else {
            panic!("Log Add");
        };
        assert!(form.input.focus_handle(app).is_focused(window));
        assert_eq!(form.input.read(app).value(), "W".repeat(240));
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Edited literal");
    draw(cx);
    click(cx, "log-word-0");
    cx.update(|_, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Configure(_, form) = &picker.phase else {
            panic!("Log Add");
        };
        assert_eq!(form.editor.words[1], "Edited literal");
    });
    assert_eq!(saved_snapshot(&studio, cx), before);
}

fn mount_multiline_log_edit(
    app: &mut TestAppContext,
) -> (Entity<Studio>, &mut VisualTestContext, String) {
    let (studio, cx) = mount(
        app,
        json!([{"id":"team","name":"Team","type":"Text","scope":"input"}]),
        json!([]),
    );
    drag_log_to_canvas(&studio, cx);
    cx.simulate_input("Seed");
    draw(cx);
    click(cx, "commit-insert");
    log_on_card(&studio, cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);

    let literal = format!("Hello{}", "\n".repeat(20));
    cx.update(|_, c| c.write_to_clipboard(ClipboardItem::new_string(literal.clone())));
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    cx.simulate_input("{Team");
    draw(cx);
    assert!(cx.debug_bounds("log-choice-0").is_some());
    cx.simulate_keystrokes("enter");
    draw(cx);
    (studio, cx, literal)
}

const LONG_CHIP_NAME: &str = "Review note for the international shipping report";

fn mount_long_chip_edit<'a>(
    app: &'a mut TestAppContext,
    name: &str,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    let vars = json!([
        {"id":"team","name":"Team","type":"Text","scope":"input"},
        {"id":"review-note","name":name,"type":"Text","scope":"input"}
    ]);
    let body = json!([{
        "kind":"action","id":"log","action":"system.log","version":1,"outputs":{},
        "inputs":{"message":{"kind":"text_parts","parts":[
            {"kind":"literal","value":"Message: "},
            {"kind":"text","id":"team"},
            {"kind":"text","id":"review-note"}
        ]}}
    }]);
    let (studio, cx) = mount(app, vars, body);
    studio.update_in(cx, |s, w, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("log").unwrap());
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        c.notify();
    });
    draw(cx);
    click(cx, "edit-message");
    (studio, cx)
}

#[gpui::test]
fn log_compact_chip_bounds_keep_remove_control_and_full_accessible_name(app: &mut TestAppContext) {
    let (studio, cx) = mount_long_chip_edit(app, LONG_CHIP_NAME);
    let before = saved_snapshot(&studio, cx);
    cx.simulate_resize(size(px(640.), px(480.)));
    draw(cx);
    let field = cx.debug_bounds("mixed-log-field").unwrap();
    let chip = cx.debug_bounds("log-chip-1").unwrap();
    let label = cx.debug_bounds("log-chip-label-1").unwrap();
    let remove = cx.debug_bounds("log-chip-remove-1").unwrap();
    assert!(chip.is_contained_within(&field), "{chip:?} in {field:?}");
    assert!(label.is_contained_within(&chip), "{label:?} in {chip:?}");
    assert!(remove.is_contained_within(&chip), "{remove:?} in {chip:?}");
    assert!(label.size.width > px(0.) && label.right() <= remove.left());
    assert!(remove.size.width > px(0.) && chip.size.height == px(metrics::BUTTON));
    let tree: Value =
        serde_json::from_str(&cx.update(|w, _| w.debug_a11y_tree_json().unwrap())).unwrap();
    let full_name = format!("Remove {LONG_CHIP_NAME}");
    assert!(
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .any(|node| { node["aria"]["role"] == "Button" && node["aria"]["label"] == full_name })
    );

    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    cx.update(|w, c| {
        let log = studio
            .read(c)
            .property
            .as_ref()
            .unwrap()
            .log
            .as_ref()
            .unwrap();
        assert!(log.control(Change::Remove(1)).is_focused(w));
    });
    cx.simulate_keystrokes("space");
    draw(cx);
    assert!(cx.debug_bounds("log-chip-1").is_none());
    assert_eq!(saved_snapshot(&studio, cx), before);
    click(cx, "apply-message");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(
            saved(draft).unwrap(),
            &[
                Part::Literal("Message: ".into()),
                Part::Text(Id::new("team").unwrap()),
            ]
        );
        assert_eq!(draft.editor().undo_depth(), before.1 + 1);
    });
}

#[gpui::test]
fn log_brace_compact_multiline_literal_keeps_controls_and_exact_input(app: &mut TestAppContext) {
    let (studio, cx, literal) = mount_multiline_log_edit(app);
    let before = saved_snapshot(&studio, cx);
    let word = cx.debug_bounds("log-word-0").unwrap();
    let label = cx.debug_bounds("log-word-label-0").unwrap();
    let field = cx.debug_bounds("mixed-log-field").unwrap();
    assert!(label.is_contained_within(&word), "{label:?} in {word:?}");
    assert!(word.is_contained_within(&field), "{word:?} in {field:?}");
    assert!(
        label.size.height <= px(3. * metrics::BODY_LINE),
        "{label:?}"
    );
    assert_log_control_visible(cx, "properties-scroll", "log-text-slot");
    cx.update(|window, app| {
        let edit = studio.read(app).property.as_ref().unwrap();
        assert!(edit.input.focus_handle(app).is_focused(window));
        assert_eq!(edit.input.read(app).value(), "");
        let tree = window.debug_a11y_tree_json().unwrap();
        assert!(tree.contains("Remove Team"));
    });

    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert_log_control_visible(cx, "properties-scroll", "log-chip-0");
    cx.update(|window, app| {
        let log = studio
            .read(app)
            .property
            .as_ref()
            .unwrap()
            .log
            .as_ref()
            .unwrap();
        assert!(log.control(Change::Remove(0)).is_focused(window));
    });

    cx.simulate_keystrokes("shift-tab enter");
    draw(cx);
    assert_log_control_visible(cx, "properties-scroll", "log-text-slot");
    cx.update(|window, app| {
        let edit = studio.read(app).property.as_ref().unwrap();
        assert!(edit.input.focus_handle(app).is_focused(window));
        assert_eq!(edit.input.read(app).value(), literal);
    });
    assert_eq!(saved_snapshot(&studio, cx), before);
}

fn assert_log_control_visible(
    cx: &mut VisualTestContext,
    scroll: &'static str,
    target: &'static str,
) {
    let viewport = cx.debug_bounds(scroll).expect(scroll);
    let control = cx.debug_bounds(target).expect(target);
    assert!(
        control.top() >= viewport.top() && control.bottom() <= viewport.bottom(),
        "{target} at {control:?} clipped by {viewport:?}"
    );
}

#[gpui::test]
fn log_brace_keyboard_reveals_controls_in_scrolled_compact_forms(app: &mut TestAppContext) {
    let (studio, cx) = mount_long_log_add(app);
    cx.update(|_, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Configure(_, form) = &picker.phase else {
            panic!("Log Add");
        };
        assert!(form.scroll.max_offset().y > px(0.));
    });

    cx.simulate_keystrokes("shift-[->{");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.update(|window, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Configure(_, form) = &picker.phase else {
            panic!("Log Add");
        };
        assert!(form.editor.control(Change::Toggle).is_focused(window));
    });
    assert_log_control_visible(cx, "log-add-fields", "log-insert-0");

    // The first activation dismisses the typed query. The next opens the
    // picker from the toggle while the mixed field is near the scroll edge.
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds("log-data-list").is_none());
    cx.simulate_keystrokes("tab enter");
    draw(cx);
    assert_log_control_visible(cx, "log-add-fields", "log-text-slot");
    assert_log_control_visible(cx, "log-add-fields", "log-data-list");

    cx.simulate_keystrokes("tab tab tab tab tab");
    draw(cx);
    assert_log_control_visible(cx, "log-add-fields", "log-choice-3");
    assert_log_control_visible(cx, "log-data-list", "log-choice-3");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("log-data-list").is_none());

    cx.simulate_resize(size(px(1440.), px(900.)));
    draw(cx);
    click(cx, "commit-insert");
    let before = saved_snapshot(&studio, cx);
    log_on_card(&studio, cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    cx.update(|window, app| {
        assert!(
            studio
                .read(app)
                .property
                .as_ref()
                .unwrap()
                .cancel
                .is_focused(window)
        );
    });
    assert_log_control_visible(cx, "properties-scroll", "cancel-message");

    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.update(|window, app| {
        assert!(
            studio
                .read(app)
                .property
                .as_ref()
                .unwrap()
                .apply
                .is_focused(window)
        );
    });
    assert_log_control_visible(cx, "properties-scroll", "apply-message");
    click(cx, "cancel-message");
    assert_eq!(saved_snapshot(&studio, cx), before);
}

#[gpui::test]
fn log_brace_library_and_action_search_share_the_add_editor(app: &mut TestAppContext) {
    let vars = json!([{"id":"team","name":"Team","type":"Text","scope":"input"}]);
    let (studio, cx) = mount(app, vars, json!([]));
    let before = saved_snapshot(&studio, cx);

    filter_library_to_log(&studio, cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_input("{team");
    draw(cx);
    assert_open_by_field(cx);
    assert!(cx.debug_bounds("log-choice-0").is_some());
    cx.simulate_keystrokes("escape escape");
    draw(cx);
    assert_eq!(saved_snapshot(&studio, cx), before);

    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    cx.simulate_keystrokes("a l o g enter");
    draw(cx);
    cx.simulate_input("{team");
    draw(cx);
    assert_open_by_field(cx);
    assert!(cx.debug_bounds("log-choice-0").is_some());
    cx.simulate_keystrokes("escape escape");
    draw(cx);
    assert_eq!(saved_snapshot(&studio, cx), before);
}

#[gpui::test]
fn log_brace_whole_reference_noop_and_bulk_literal_input(app: &mut TestAppContext) {
    let vars = json!([{"id":"team","name":"Team","type":"Text","scope":"input"}]);
    let body = json!([{
        "kind":"action","id":"log","action":"system.log","version":1,"outputs":{},
        "inputs":{"message":{"kind":"variable","id":"team"}}
    }]);
    let (studio, cx) = mount(app, vars, body);
    studio.update_in(cx, |s, w, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("log").unwrap());
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        c.notify();
    });
    draw(cx);
    let before = saved_snapshot(&studio, cx);
    click(cx, "edit-message");
    assert!(cx.debug_bounds("log-chip-0").is_some());
    click(cx, "apply-message");
    assert_eq!(saved_snapshot(&studio, cx), before);

    click(cx, "edit-message");
    cx.update(|_, c| c.write_to_clipboard(ClipboardItem::new_string("{".to_owned())));
    cx.simulate_keystrokes("ctrl-v");
    draw(cx);
    assert!(cx.debug_bounds("log-data-list").is_none());
    let field = studio.read_with(cx, |s, _| s.property.as_ref().unwrap().input.clone());
    field.update_in(cx, |input, w, c| {
        input.replace_and_mark_text_in_range(None, "{Te", None, w, c);
    });
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(saved_snapshot(&studio, cx), before);
    field.update_in(cx, |input, w, c| {
        input.replace_text_in_range(None, "{Team}", w, c);
    });
    draw(cx);
    assert!(cx.debug_bounds("log-data-list").is_none());
    // The platform may deliver more than one committed character at once.
    field.update_in(cx, |input, w, c| {
        input.replace_text_in_range(None, "{tea", w, c)
    });
    draw(cx);
    assert!(cx.debug_bounds("log-choice-0").is_some());
    cx.simulate_keystrokes("escape enter");
    draw(cx);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(
            saved(draft).unwrap(),
            &[
                Part::Text(Id::new("team").unwrap()),
                Part::Literal("{{Team}{tea".into()),
            ]
        );
        assert_eq!(draft.editor().undo_depth(), before.1 + 1);
    });
}
