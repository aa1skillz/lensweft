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
    crate::studio::step_shown::one_field_at_a_time::turn_off();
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

/// Focus the field as Check and Where used do, which also scrolls to it.
fn reach(studio: &Entity<Studio>, cx: &mut VisualTestContext, slot: usize) {
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.file_focus[slot], c);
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

/// The control of a field is the last thing of its row.
fn control(cx: &mut VisualTestContext, slot: usize) -> gpui::Point<Pixels> {
    let row = cx.debug_bounds(key("r4-config-field-row", slot));
    let row = row.unwrap_or_else(|| panic!("no field {slot}"));
    gpui::point(row.left() + px(24.), row.bottom() - px(16.))
}

/// Nothing is there but the canvas.
fn press_empty_canvas(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let start = studio.read_with(cx, |s, _| s.scroll.bounds());
    cx.simulate_click(
        start.bottom_left() + gpui::point(px(300.), px(-90.)),
        Default::default(),
    );
    cx.run_until_parked();
}

fn click_row(studio: &Entity<Studio>, cx: &mut VisualTestContext, slot: usize) {
    reach(studio, cx, slot);
    let at = control(cx, slot);
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// The keyboard is in this field of the chosen step.
/// A list fades out for a moment.
fn list_has_closed(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
        });
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
    }
    cx.run_until_parked();
}

fn open_at(studio: &Entity<Studio>, cx: &mut VisualTestContext, slot: usize) -> bool {
    cx.run_until_parked();
    cx.update(|w, app| {
        let s = studio.read(app);
        s.shows_step_form() && s.at_field(slot, w, app)
    })
}

/// The form of the step holds nothing that the workflow does not.
fn closed(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> bool {
    cx.run_until_parked();
    studio.read_with(cx, |s, c| !s.step_form_changed(c) && !s.form_waits(c))
}

fn value(studio: &Entity<Studio>, cx: &mut VisualTestContext, at: usize, name: &str) -> Value {
    let wire: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    wire["body"][at]["inputs"][name]["value"]["value"].clone()
}

fn depth(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    snapshot(studio, cx).1
}

fn slot_focused(studio: &Entity<Studio>, cx: &mut VisualTestContext, slot: usize) -> bool {
    open_at(studio, cx, slot)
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
                assert!(open_at(&studio, cx, 0), "click opens in place: {label}");
                assert_eq!(snapshot(&studio, cx), start, "opening writes nothing");
                let field = cx.debug_bounds("r4-config-field-row-0").unwrap();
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
                assert!(open_at(&studio, cx, 0), "Enter opens in place: {label}");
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
        assert!(open_at(&studio, cx, 1));
        replace(cx, "12x");
        keys(cx, "enter");
        assert!(open_at(&studio, cx, 1), "a refused value keeps its field");
        assert!(cx.debug_bounds("configuration-refusal-1").is_some());
        assert_eq!(snapshot(&studio, cx), start);

        // Leaving by Tab or by a press elsewhere is refused too, and the press
        // does nothing behind the field.
        keys(cx, "tab");
        assert!(open_at(&studio, cx, 1));
        let head = cx.debug_bounds("properties-head").unwrap();
        cx.simulate_click(
            gpui::point(head.left() + px(4.), head.bottom() - px(2.)),
            Default::default(),
        );
        cx.run_until_parked();
        assert!(cx.debug_bounds("configuration-refusal-1").is_some());
        assert_eq!(snapshot(&studio, cx), start);
        // The reason stands under the field.
        let field = cx.debug_bounds("r4-config-field-row-1").unwrap();
        let text = gpui::point(field.left() + px(20.), field.top() + px(38.));
        cx.simulate_click(text, Default::default());
        assert!(open_at(&studio, cx, 1));
        let still = input(&studio, cx);
        still.read_with(cx, |input, _| assert_eq!(input.value(), "12x"));

        // Repairing the text drops the reason at once.
        replace(cx, "12");
        assert!(cx.debug_bounds("configuration-refusal-1").is_none());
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
    let next = control(cx, 1);
    cx.simulate_click(next, Default::default());
    assert_eq!(value(&studio, cx, 0, "text"), json!("first"));
    assert_eq!(depth(&studio, cx), start + 1);
    assert!(open_at(&studio, cx, 1), "the clicked field opens");

    // Tab and Shift+Tab commit and walk on exactly as from the closed field.
    replace(cx, "9");
    keys(cx, "tab");
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 0, "width"), json!(9));
    assert_eq!(depth(&studio, cx), start + 2);
    assert!(!slot_focused(&studio, cx, 1), "Tab moves on");
    let field = |cx: &mut VisualTestContext| {
        cx.update(|w, app| studio.read(app).step_row_with_keys(w, app))
    };
    let after = field(cx);
    reach(&studio, cx, 1);
    keys(cx, "tab");
    assert_eq!(field(cx), after, "Tab order");
    reach(&studio, cx, 1);
    keys(cx, "shift-tab");
    let before = field(cx);
    reach(&studio, cx, 1);
    replace(cx, "10");
    keys(cx, "shift-tab");
    assert_eq!(value(&studio, cx, 0, "width"), json!(10));
    assert_eq!(field(cx), before);

    // A press on something that is not a control.
    click_row(&studio, cx, 2);
    replace(cx, "-");
    let head = cx.debug_bounds("properties-head").unwrap();
    cx.simulate_click(head.center(), Default::default());
    press_empty_canvas(&studio, cx);
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 0, "pad"), json!("-"));
    assert_eq!(depth(&studio, cx), start + 4);
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("pad").unwrap());
        c.notify();
    });
    cx.run_until_parked();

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
    assert!(open_at(&studio, cx, 0));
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
    press_empty_canvas(&studio, cx);
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 2, "text"), json!("Tiếng Việt"));
    assert_eq!(depth(&studio, cx), start.1 + 1);
}

#[gpui::test]
fn u1_choice_fields_choose_in_place(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    for (locale, dark) in [(Locale::En, true), (Locale::Vi, false)] {
        for viewport in SIZES {
            mount(&studio, cx, locale, dark, viewport, "not");
            let start = depth(&studio, cx);
            let was = value(&studio, cx, 1, "value");
            reach(&studio, cx, 0);
            assert!(open_at(&studio, cx, 0), "{viewport:?}");
            let pick = |cx: &mut VisualTestContext| {
                keys(cx, "enter");
                keys(
                    cx,
                    if was == json!(true) {
                        "home down enter"
                    } else {
                        "home enter"
                    },
                );
                list_has_closed(cx);
            };
            pick(cx);
            assert_eq!(value(&studio, cx, 1, "value"), was, "a pick only stages");
            keys(cx, "escape");
            assert!(closed(&studio, cx) && open_at(&studio, cx, 0));
            assert_eq!(depth(&studio, cx), start);

            reach(&studio, cx, 0);
            pick(cx);
            keys(cx, "tab");
            assert!(closed(&studio, cx));
            assert_ne!(value(&studio, cx, 1, "value"), was);
            assert_eq!(depth(&studio, cx), start + 1);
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
            _ => {
                let choice = studio.read_with(cx, |s, _| dv21_form(s).rows[0].focus.clone());
                cx.update(|w, c| w.focus(&choice, c));
                keys(cx, "enter");
            }
        }
        assert_eq!(snapshot(&studio, cx), start, "{how} writes nothing");
        studio.read_with(cx, |s, app| {
            let form = dv21_form(s);
            let row = &form.rows[0];
            assert!(form.list_is_open(0), "{how}");
            assert_ne!(
                row.literal().map(|input| input.read(app).value()),
                Some("{")
            );
        });
        keys(cx, "down enter");
        list_has_closed(cx);
        studio.read_with(cx, |s, _| {
            let mode = dv21_form(s).rows[0].text_modes.as_ref().unwrap().mode;
            assert!(mode == TextMode::Variable, "{how}");
        });
        keys(cx, "escape");
    }
    // Inside longer text a brace is only a brace.
    mount(&studio, cx, Locale::En, false, SIZES[0], "trim");
    click_row(&studio, cx, 0);
    replace(cx, "a{");
    assert!(open_at(&studio, cx, 0));
    keys(cx, "enter");
    assert_eq!(value(&studio, cx, 2, "text"), json!("a{"));

    mount(&studio, cx, Locale::En, false, SIZES[0], "bound");
    studio.read_with(cx, |s, _| {
        let row = &dv21_form(s).rows[0];
        assert_eq!(row.selected().unwrap().0.as_str(), "src");
    });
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
    // The panel closes, which is leaving the field: its text is kept.
    assert!(closed(&studio, cx));
    assert_eq!(value(&studio, cx, 2, "text"), json!("still here"));
    assert_eq!(depth(&studio, cx), start.1 + 1);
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
    assert!(open_at(&studio, cx, 0));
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
        (Locale::En, "Use data from a step"),
        (Locale::Vi, "Lấy dữ liệu từ bước trước"),
    ] {
        mount(&studio, cx, locale, false, SIZES[1], "pad");
        click_row(&studio, cx, 0);
        let tree = nodes(cx);
        assert!(named(&tree, "Button", button) >= 1, "{locale:?}");
        assert!(
            named(&tree, "TextInput", "") + named(&tree, "MultilineTextInput", "") > 0,
            "the text field has a name"
        );
        keys(cx, "escape");
        click_row(&studio, cx, 3);
        let tree = nodes(cx);
        assert!(
            named(
                &tree,
                "Button",
                locale.label(Msg::Source("Add on the", "Thêm vào bên"))
            ) >= 1
        );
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
        let start = snapshot(&studio, cx);
        for slot in [4, 0, 3, 1] {
            reach(&studio, cx, slot);
            assert!(open_at(&studio, cx, slot));
            let shown = cx.debug_bounds("r4-config-fields-aperture").unwrap();
            let name = cx.debug_bounds(key("r4-field-heading", slot)).unwrap();
            assert!(
                shown.contains(&name.origin),
                "the name of {slot} is in sight: {locale:?} {shown:?} {name:?}"
            );
        }
        assert_eq!(snapshot(&studio, cx), start, "looking writes nothing");
    }
}
