//! Mounted proof that a Properties row edits its own value: real keys, real
//! clicks and platform-style composition against the painted window.
use super::*;
use gpui::EntityInputHandler;

/// A real click that leaves an open field where it is.
fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

const SIZES: [(f32, f32); 3] = [(1440., 900.), (1024., 768.), (640., 430.)];

fn step(id: &str, action: &str, inputs: Value, outputs: Value) -> Value {
    json!({"kind":"action","id":id,"action":action,"version":1,"inputs":inputs,"outputs":outputs})
}

fn text(value: &str) -> Value {
    json!({"kind":"literal","value":{"type":"Text","value":value}})
}

fn mount(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    dark: bool,
    (width, height): (f32, f32),
    selected: &str,
) {
    cx.simulate_resize(size(px(width), px(height)));
    let mut wire = json!({
        "schema_version": 1, "workflow_id": "inline", "name": "Inline", "revision": 1,
        "resources": [], "subflows": [], "layout": {"positions": {}},
    });
    wire["variables"] = json!([
        {"id":"src","name":"Customer","scope":"input","type":"Text"},
        {"id":"flag","name":"Ready","scope":"input","type":"Boolean"},
        {"id":"text","name":"Result","scope":"output","type":"Text"},
        {"id":"answer","name":"Answer","scope":"output","type":"Boolean"},
    ]);
    wire["body"] = json!([
        step(
            "pad",
            "text.pad",
            json!({
                "text": text("abc"),
                "width": {"kind":"literal","value":{"type":"Integer","value":8}},
                "pad": text("0"),
                "side": text("left"),
            }),
            json!({"text":"text"}),
        ),
        step(
            "not",
            "boolean.not",
            json!({"value":{"kind":"literal","value":{"type":"Boolean","value":true}}}),
            json!({"result":"answer"}),
        ),
        step(
            "trim",
            "text.trim",
            json!({"text": text("old")}),
            json!({"text":"text"})
        ),
        step(
            "bound",
            "text.trim",
            json!({"text":{"kind":"variable","id":"src"}}),
            json!({"text":"text"}),
        ),
    ]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic workflow")
    };
    let mut draft = Draft::new(workflow);
    draft.selected = Some(Id::new(selected).unwrap());
    studio.update_in(cx, |s, w, c| {
        s.picker = None;
        s.locale = locale;
        s.apply_theme(dark, c);
        s.replace_document(Document::Editable(Box::new(draft)), "Inline", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
        c.notify();
    });
    cx.run_until_parked();
}

fn key(prefix: &str, slot: usize) -> &'static str {
    Box::leak(format!("{prefix}-{slot}").into_boxed_str())
}

/// The closed control of a field, whichever Properties route paints it.
fn row(cx: &mut VisualTestContext, slot: usize) -> &'static str {
    ["saved-all-field", "file-edit"]
        .map(|prefix| key(prefix, slot))
        .into_iter()
        .find(|selector| cx.debug_bounds(selector).is_some())
        .unwrap_or_else(|| panic!("no control for field {slot}"))
}

/// Focus the field as Tab would, which also scrolls it into view.
fn reach(studio: &Entity<Studio>, cx: &mut VisualTestContext, slot: usize) {
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.file_focus[slot], c);
        s.binding_scroll.fields[slot].scroll_to(w, c);
        c.notify();
    });
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.simulate_next_frame(app);
            w.refresh();
            w.draw(app).clear(app);
        });
    }
    cx.run_until_parked();
}

fn click_row(studio: &Entity<Studio>, cx: &mut VisualTestContext, slot: usize) {
    reach(studio, cx, slot);
    let selector = row(cx, slot);
    press(cx, selector);
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn open_at(cx: &mut VisualTestContext, slot: usize) -> bool {
    cx.debug_bounds("insert-picker").is_none()
        && cx.debug_bounds(key("field-inline", slot)).is_some()
}

fn closed(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> bool {
    studio.read_with(cx, |s, _| s.picker.is_none())
}

fn value(studio: &Entity<Studio>, cx: &mut VisualTestContext, at: usize, name: &str) -> Value {
    let wire: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    wire["body"][at]["inputs"][name]["value"]["value"].clone()
}

fn depth(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    snapshot(studio, cx).1
}

fn slot_focused(studio: &Entity<Studio>, cx: &mut VisualTestContext, slot: usize) -> bool {
    cx.update(|w, app| studio.read(app).file_focus[slot].is_focused(w))
}

/// The text field that has the keyboard.
fn input(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Entity<TextInput> {
    cx.update(|w, app| {
        dv21_form(studio.read(app))
            .rows
            .iter()
            .filter_map(|row| row.literal())
            .find(|input| input.focus_handle(app).is_focused(w))
            .cloned()
            .expect("a focused text field")
    })
}

fn replace(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[gpui::test]
fn u1_text_edits_in_its_row_by_mouse_and_keyboard(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
        for viewport in SIZES {
            for (step, at) in [("pad", 0), ("trim", 2)] {
                mount(&studio, cx, locale, dark, viewport, step);
                let label = format!("{locale:?} {viewport:?} {step}");
                let start = snapshot(&studio, cx);

                click_row(&studio, cx, 0);
                assert!(open_at(cx, 0), "click opens in place: {label}");
                assert_eq!(snapshot(&studio, cx), start, "opening writes nothing");
                let field = cx.debug_bounds("field-inline-0").unwrap();
                assert!(
                    field.left() >= px(0.) && field.right() <= px(viewport.0),
                    "inside the window: {label} {field:?}"
                );
                replace(cx, "Nguyễn Ánh");
                keys(cx, "enter");
                assert!(closed(&studio, cx), "Enter commits: {label}");
                assert_eq!(value(&studio, cx, at, "text"), json!("Nguyễn Ánh"));
                assert_eq!(depth(&studio, cx), start.1 + 1, "one undo: {label}");
                assert!(slot_focused(&studio, cx, 0), "focus returns: {label}");

                keys(cx, "enter");
                assert!(open_at(cx, 0), "Enter opens in place: {label}");
                replace(cx, "discard me");
                keys(cx, "escape");
                assert!(closed(&studio, cx));
                assert_eq!(value(&studio, cx, at, "text"), json!("Nguyễn Ánh"));
                assert_eq!(depth(&studio, cx), start.1 + 1, "Escape: {label}");
                assert!(slot_focused(&studio, cx, 0));

                // Open and leave without a change: no edit.
                keys(cx, "enter");
                keys(cx, "enter");
                assert!(closed(&studio, cx));
                assert_eq!(depth(&studio, cx), start.1 + 1, "unchanged: {label}");

                studio.update_in(cx, |s, w, c| {
                    s.execute(crate::studio::palette::Command::Undo, w, c)
                });
                cx.run_until_parked();
                assert_eq!(depth(&studio, cx), start.1);
                assert_ne!(value(&studio, cx, at, "text"), json!("Nguyễn Ánh"));
            }
        }
    }
}

#[gpui::test]
fn u1_invalid_text_stays_in_the_field_with_its_reason(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for viewport in SIZES {
        mount(&studio, cx, Locale::En, false, viewport, "pad");
        let start = snapshot(&studio, cx);
        click_row(&studio, cx, 1);
        assert!(open_at(cx, 1));
        replace(cx, "12x");
        keys(cx, "enter");
        assert!(open_at(cx, 1), "a refused value keeps its field");
        assert!(cx.debug_bounds("field-inline-error-1").is_some());
        assert_eq!(snapshot(&studio, cx), start);

        // Leaving by Tab or by a press elsewhere is refused too, and the press
        // does nothing behind the field.
        keys(cx, "tab");
        assert!(open_at(cx, 1));
        let field = cx.debug_bounds("field-inline-1").unwrap();
        cx.simulate_click(
            gpui::point(field.left() + px(8.), field.top() - px(50.)),
            Default::default(),
        );
        cx.run_until_parked();
        assert!(open_at(cx, 1));
        let still = input(&studio, cx);
        still.read_with(cx, |input, _| assert_eq!(input.value(), "12x"));
        assert_eq!(snapshot(&studio, cx), start);

        // Repairing the text drops the reason at once.
        replace(cx, "12");
        assert!(cx.debug_bounds("field-inline-error-1").is_none());
        keys(cx, "enter");
        assert!(closed(&studio, cx));
        assert_eq!(value(&studio, cx, 0, "width"), json!(12));
        assert_eq!(depth(&studio, cx), start.1 + 1);
    }
}

#[gpui::test]
fn u1_leaving_a_field_commits_it_once(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "pad");
    let start = depth(&studio, cx);

    // One click both commits this field and opens the next one.
    click_row(&studio, cx, 0);
    replace(cx, "first");
    let next = row(cx, 1);
    press(cx, next);
    assert_eq!(value(&studio, cx, 0, "text"), json!("first"));
    assert_eq!(depth(&studio, cx), start + 1);
    assert!(open_at(cx, 1), "the clicked field opens");

    // Tab and Shift+Tab commit and walk on exactly as from the closed field.
    replace(cx, "9");
    keys(cx, "tab");
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 0, "width"), json!(9));
    assert_eq!(depth(&studio, cx), start + 2);
    let after = cx.update(|w, app| w.focused(app));
    reach(&studio, cx, 1);
    keys(cx, "tab");
    assert!(!slot_focused(&studio, cx, 1), "Tab moves on");
    assert_eq!(cx.update(|w, app| w.focused(app)), after, "Tab order");
    reach(&studio, cx, 1);
    keys(cx, "shift-tab");
    let before = cx.update(|w, app| w.focused(app));
    reach(&studio, cx, 1);
    keys(cx, "enter");
    replace(cx, "10");
    keys(cx, "shift-tab");
    assert_eq!(value(&studio, cx, 0, "width"), json!(10));
    assert_eq!(cx.update(|w, app| w.focused(app)), before);

    // A press on something that is not a control.
    click_row(&studio, cx, 2);
    replace(cx, "-");
    let heading = cx.debug_bounds("field-inline-2").unwrap();
    cx.simulate_click(
        gpui::point(heading.left() + px(2.), heading.top() - px(8.)),
        Default::default(),
    );
    cx.run_until_parked();
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 0, "pad"), json!("-"));
    assert_eq!(depth(&studio, cx), start + 4);

    // A focus move without key or press, as assistive technology makes it.
    click_row(&studio, cx, 2);
    replace(cx, "+");
    cx.update(|w, app| {
        let next = studio.read(app).file_focus[0].clone();
        w.focus(&next, app);
    });
    cx.run_until_parked();
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 0, "pad"), json!("+"));
    assert_eq!(depth(&studio, cx), start + 5);
    assert!(
        slot_focused(&studio, cx, 0),
        "focus stays where it was sent"
    );
}

/// A screen reader presses a row of Actions while a field is open. The field is
/// saved, which makes a new revision, and the action is added all the same. A
/// list that is out of date for another reason still adds nothing.
#[gpui::test]
fn u1_a_screen_reader_adds_an_action_from_an_open_field(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let entry = crate::catalog::registered_entry("text.trim", 1).unwrap();
    for behind in [0, 1] {
        mount(&studio, cx, Locale::En, false, SIZES[0], "pad");
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Actions, w) {
                s.toggle_panel(Panel::Actions, w, c);
            }
        });
        cx.run_until_parked();
        let start = depth(&studio, cx);
        click_row(&studio, cx, 0);
        replace(cx, "first");
        studio.update_in(cx, |s, w, c| {
            let painted = s.document.editable().unwrap().document().revision();
            s.add_with_open_field(entry, painted - behind, w, c);
        });
        cx.run_until_parked();
        assert_eq!(value(&studio, cx, 0, "text"), json!("first"));
        assert_eq!(depth(&studio, cx), start + 1);
        studio.read_with(cx, |s, _| {
            let form = s.picker.as_ref().map(|picker| &picker.phase);
            let opens = matches!(form, Some(Phase::Bindings(form)) if form.entry.id == "text.trim");
            assert_eq!(opens, behind == 0);
        });
    }
}

#[gpui::test]
fn u1_composition_is_never_cut_or_committed_twice(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::Vi, false, SIZES[1], "trim");
    let start = snapshot(&studio, cx);
    click_row(&studio, cx, 0);
    replace(cx, "Ti");
    let field = input(&studio, cx);
    field.update_in(cx, |input, w, c| {
        input.replace_and_mark_text_in_range(None, "ê", None, w, c)
    });
    // Enter belongs to the composition.
    keys(cx, "enter");
    assert!(open_at(cx, 0));
    assert_eq!(snapshot(&studio, cx), start);
    field.update_in(cx, |input, w, c| {
        input.replace_text_in_range(None, "ếng", w, c)
    });
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), start);

    // A press elsewhere ends the composition with the text it shows.
    field.update_in(cx, |input, w, c| {
        input.replace_and_mark_text_in_range(None, " Việt", None, w, c)
    });
    cx.run_until_parked();
    let field = cx.debug_bounds("field-inline-0").unwrap();
    cx.simulate_click(
        gpui::point(field.left() + px(2.), field.top() - px(8.)),
        Default::default(),
    );
    cx.run_until_parked();
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 2, "text"), json!("Tiếng Việt"));
    assert_eq!(depth(&studio, cx), start.1 + 1);
}

#[gpui::test]
fn u1_choice_fields_choose_in_place(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for (locale, dark) in [(Locale::En, true), (Locale::Vi, false)] {
        for viewport in SIZES {
            for (step, at, slot, name, first, second) in [
                ("not", 1, 0, "value", json!(true), json!(false)),
                ("pad", 0, 3, "side", json!("left"), json!("right")),
            ] {
                mount(&studio, cx, locale, dark, viewport, step);
                let start = depth(&studio, cx);
                click_row(&studio, cx, slot);
                assert!(
                    open_at(cx, slot),
                    "{step} {viewport:?} {:?} {:?}",
                    cx.debug_bounds("properties-scroll"),
                    ["saved-all-field", "file-edit", "field-inline"]
                        .map(|prefix| cx.debug_bounds(key(prefix, slot)))
                );
                keys(cx, "down");
                assert_eq!(value(&studio, cx, at, name), first, "arrows only stage");
                keys(cx, "escape");
                assert_eq!(value(&studio, cx, at, name), first);
                assert_eq!(depth(&studio, cx), start);

                keys(cx, "enter");
                keys(cx, "down");
                keys(cx, "enter");
                assert!(closed(&studio, cx));
                assert_eq!(value(&studio, cx, at, name), second);
                assert_eq!(depth(&studio, cx), start + 1);
                assert!(slot_focused(&studio, cx, slot));

                // Clicking the saved choice is no edit, the other one is one edit.
                for choice in [0, 1] {
                    let was = value(&studio, cx, at, name);
                    let count = depth(&studio, cx);
                    click_row(&studio, cx, slot);
                    let prefix = format!("field-inline-choice-{slot}");
                    press(cx, key(&prefix, choice));
                    assert!(closed(&studio, cx), "a click chooses and saves");
                    let changed = usize::from(value(&studio, cx, at, name) != was);
                    assert_eq!(depth(&studio, cx), count + changed);
                }
                assert!(depth(&studio, cx) > start + 1, "a click can change it");
            }
        }
    }
}

#[gpui::test]
fn u1_a_value_switches_to_a_variable_and_a_variable_opens_its_choice(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for how in ["brace", "shortcut", "button"] {
        mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
        let start = snapshot(&studio, cx);
        click_row(&studio, cx, 0);
        match how {
            "brace" => {
                keys(cx, "ctrl-a backspace");
                cx.simulate_input("{");
                cx.run_until_parked();
            }
            "shortcut" => keys(cx, "alt-b"),
            _ => press(cx, "field-use-variable-0"),
        }
        assert!(
            cx.debug_bounds("insert-picker").is_some(),
            "{how} opens the variable choice"
        );
        assert_eq!(snapshot(&studio, cx), start, "{how} writes nothing");
        studio.read_with(cx, |s, app| {
            let row = &dv21_form(s).rows[0];
            assert!(row.text_modes.as_ref().unwrap().mode == TextMode::Variable);
            assert_ne!(
                row.literal().map(|input| input.read(app).value()),
                Some("{")
            );
        });
        keys(cx, "escape");
    }
    // Inside longer text a brace is only a brace.
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    click_row(&studio, cx, 0);
    replace(cx, "a{");
    assert!(open_at(cx, 0));
    keys(cx, "enter");
    assert_eq!(value(&studio, cx, 2, "text"), json!("a{"));

    mount(&studio, cx, Locale::En, false, SIZES[0], "bound");
    click_row(&studio, cx, 0);
    assert!(cx.debug_bounds("insert-picker").is_some());
    assert!(cx.debug_bounds("field-inline-0").is_none());
}

#[gpui::test]
fn u1_a_field_keeps_its_text_when_the_window_shrinks(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    let start = snapshot(&studio, cx);
    click_row(&studio, cx, 0);
    replace(cx, "still here");
    cx.simulate_resize(size(px(640.), px(430.)));
    cx.run_until_parked();
    studio.read_with(cx, |s, app| {
        let row = &dv21_form(s).rows[0];
        assert_eq!(row.literal().unwrap().read(app).value(), "still here");
    });
    assert!(
        cx.debug_bounds("field-inline-0").is_some() || cx.debug_bounds("insert-picker").is_some(),
        "the staged text is still on screen"
    );
    assert_eq!(snapshot(&studio, cx), start);
}

#[gpui::test]
fn u1_commands_save_the_open_field_first_and_undo_stays_inside_it(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    let start = snapshot(&studio, cx);
    click_row(&studio, cx, 0);
    replace(cx, "typed");
    studio.update_in(cx, |s, w, c| {
        s.execute(crate::studio::palette::Command::Undo, w, c)
    });
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), start);
    assert!(open_at(cx, 0));
    keys(cx, "ctrl-k");
    assert_eq!(value(&studio, cx, 2, "text"), json!("typed"));
    assert_eq!(depth(&studio, cx), start.1 + 1);
    studio.read_with(cx, |s, _| assert!(s.palette.is_some()));
}

fn nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    cx.run_until_parked();
    cx.update(|w, app| {
        w.refresh();
        w.draw(app).clear(app);
        let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .cloned()
            .collect()
    })
}

fn named(nodes: &[Value], role: &str, label: &str) -> usize {
    nodes
        .iter()
        .filter(|node| {
            node["aria"]["role"] == role
                && node["aria"]["label"]
                    .as_str()
                    .is_some_and(|name| !name.is_empty() && name.contains(label))
        })
        .count()
}

#[gpui::test]
fn u1_inline_fields_have_names_roles_and_reasons(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    for (locale, button) in [
        (Locale::En, "Use a data item"),
        (Locale::Vi, "Dùng mục dữ liệu"),
    ] {
        mount(&studio, cx, locale, false, SIZES[1], "pad");
        click_row(&studio, cx, 0);
        let tree = nodes(cx);
        assert_eq!(named(&tree, "Button", button), 1, "{locale:?}");
        assert!(
            named(&tree, "TextInput", "") + named(&tree, "MultilineTextInput", "") > 0,
            "the text field has a name"
        );
        keys(cx, "escape");
        click_row(&studio, cx, 3);
        let tree = nodes(cx);
        assert_eq!(named(&tree, "RadioGroup", ""), 1);
        assert_eq!(named(&tree, "RadioButton", ""), 2);
        keys(cx, "escape");
        click_row(&studio, cx, 1);
        replace(cx, "x");
        keys(cx, "enter");
        let tree = nodes(cx);
        assert!(named(&tree, "Alert", "") > 0, "the reason is announced");
        keys(cx, "escape");
    }
}

#[cfg(target_os = "linux")]
#[path = "../review5_inline_test.rs"]
mod review5_inline_test;

/// At 640x430 a field scrolled to the top used to open without its name.
#[gpui::test]
fn u2_opening_a_field_at_the_top_edge_brings_its_name_along(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for locale in [Locale::En, Locale::Vi] {
        mount(&studio, cx, locale, false, (640., 430.), "pad");
        reach(&studio, cx, 0);
        let selector = row(cx, 0);
        let control = cx.debug_bounds(selector).unwrap();
        studio.update_in(cx, |s, _, c| {
            let scroll = &s.binding_scroll.scroll;
            let top = scroll.bounds().top();
            let offset = scroll.offset();
            scroll.set_offset(point(offset.x, offset.y + top - control.top()));
            c.notify();
        });
        cx.run_until_parked();
        let name = |cx: &mut VisualTestContext| {
            let name = cx.debug_bounds("r4-property-field-heading-0").unwrap();
            studio.read_with(cx, |s, _| {
                s.binding_scroll.scroll.bounds().contains(&name.origin)
            })
        };
        assert!(!name(cx), "the scene starts with the name out of sight");
        let start = snapshot(&studio, cx);
        press(cx, selector);
        for _ in 0..3 {
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
            cx.run_until_parked();
        }
        assert!(
            open_at(cx, 0) && name(cx),
            "the name is in sight: {locale:?}"
        );
        assert_eq!(snapshot(&studio, cx), start, "opening writes nothing");
        keys(cx, "escape");
    }
}
