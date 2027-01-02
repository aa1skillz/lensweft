//! The form for code of the user: what goes in, what comes out, a try before the
//! step is there, and a step that is there already.
use super::*;
use crate::code_editor::{Language, Source};
use crate::studio::library::RunSupport;
use lensweft_editor::script::{PYTHON_STEP, ScriptSetting, script_step_for};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

/// Search the step list for the step and open its form.
fn add_step(cx: &mut VisualTestContext, locale: Locale) {
    picker(cx);
    cx.simulate_input(match locale {
        Locale::En => "Run JavaScript",
        Locale::Vi => "Chạy JavaScript",
    });
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("script-code").is_some());
}

fn opened(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = dates(app, locale);
    add_step(cx, locale);
    (studio, cx)
}

fn python(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = dates(app, locale);
    // The Linux catalogue hides steps it can only author.
    studio.update(cx, |s, _| s.library_show_all = true);
    picker(cx);
    cx.simulate_input("Python");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("script-rights").is_some());
    assert!(cx.debug_bounds("script-try").is_none());
    form(&studio, cx, |form, c| {
        let script = form.script().unwrap();
        assert_eq!(RunSupport::of(script.entry), RunSupport::WindowsOnly);
        let Source::Code(Language::Python, text) = script.code().apply(c).unwrap() else {
            panic!("expected the Python editor")
        };
        assert!(text.contains("output = "));
    });
    (studio, cx)
}

fn dates(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, locale);
    exit(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    let wire = json!({"schema_version": 1, "workflow_id": "dates", "name": "Dates", "revision": 1,
    "resources": [], "subflows": [], "layout": {"positions": {}},
    "body": [{"id": "trim", "kind": "action", "action": "text.trim", "version": 1,
        "inputs": {"text": {"kind": "literal",
            "value": {"type": "Text", "value": " 2027-08-01 "}}},
        "outputs": {"text": "start"}}],
    "variables": [
        {"id": "start", "name": "Start day", "type": "Text", "scope": "local"},
        {"id": "never", "name": "Never", "type": "Text", "scope": "local"},
    ]});
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Dates", w, c);
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
    });
    settle(cx);
    (studio, cx)
}

fn code(studio: &Entity<Studio>, cx: &mut VisualTestContext, text: &str) {
    studio.update_in(cx, |s, w, c| {
        let editor = s.table_form().unwrap().script().unwrap().code().clone();
        editor.focus(w, c);
        // The change tells Studio, which is busy here.
        w.defer(c, {
            let text = text.to_owned();
            move |w, c| editor.write(&text, w, c)
        });
    });
    settle(cx);
}

fn try_it(cx: &mut VisualTestContext) {
    click(cx, "script-try");
    wait(cx);
}

type Seen = (Vec<(String, String)>, Vec<String>, Option<String>, bool);

/// What the last try gave: the values, the lines, the fault and whether it is
/// from before a change.
fn answer(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Seen {
    let old = cx.debug_bounds("script-old").is_some();
    let (values, lines, fault) = form(studio, cx, |form, _| form.script().unwrap().answer());
    (values, lines, fault, old)
}

fn pair(name: &str, value: &str) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

/// Other text in a field of the form.
fn fill_in(cx: &mut VisualTestContext, selector: &'static str, text: &str) {
    presses::press(cx, selector);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(cx);
}

/// The settings in the step that is selected, and the names of its variables.
fn saved(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (ScriptSetting, Vec<String>) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action { action, .. }) = draft.selected_node() else {
            panic!("the step is selected")
        };
        let Action::Catalog(node) = action else {
            panic!("a script step")
        };
        let bindings = node.bindings();
        let setting = script_step_for((action.id(), action.version()), bindings).unwrap();
        let variables = draft.document().variables();
        let names = setting.results.iter().map(|one| {
            let id = &bindings.outputs[&one.name];
            let mut found = variables.iter().filter(|known| known.id == *id);
            found.next().unwrap().name.clone()
        });
        let names = names.collect();
        (setting, names)
    })
}

fn revision(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> u64 {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().revision()
    })
}

/// Even with a JS-compatible result shape, Python must never reach Try or its wire.
#[gpui::test]
fn python_with_outputs_never_enters_javascript_preview(app: &mut TestAppContext) {
    let (studio, cx) = python(app, Locale::En);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    choose(&studio, cx, part(0, Part::Reading), 1);
    code(&studio, cx, "output = {\"result\": 1}\n");
    cx.simulate_keystrokes("ctrl-enter");
    wait(cx);
    studio.update_in(cx, |s, w, c| {
        let form = s.table_form().unwrap();
        let setting = form
            .script()
            .unwrap()
            .config(Locale::En, c)
            .map_err(|p| p.words)
            .unwrap();
        assert!(
            setting.is_valid(),
            "the JS shape check alone would accept this"
        );
        assert!(matches!(s.script_wire(form, c), Err(words) if words == Locale::En.label(script::PYTHON_STATUS)));
        s.try_script(w, c);
        s.preview_asked(w, c);
    });
    wait(cx);
    form(&studio, cx, |form, _| {
        assert!(!form.script().unwrap().asked);
        assert!(!form.preview.script);
        assert!(matches!(form.preview.state, preview::State::Waiting));
        assert!(form.preview.since.is_none() && form.preview.files.is_none());
    });
    assert!(cx.debug_bounds("script-answer").is_none());
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
}

#[gpui::test]
fn python_typed_bindings_round_trip_and_edit_once(app: &mut TestAppContext) {
    let (studio, cx) = python(app, Locale::Vi);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    presses::press(cx, "script-add-input");
    choose(&studio, cx, part(1, Part::Column), 0);
    choose(&studio, cx, part(0, Part::Reading), 1);
    fill_in(cx, "script-0-to", "Độ dài");
    presses::press(cx, "python-details");
    choose(&studio, cx, Open::Option(0), 1);
    let source = "output = {\"result\": len(input[\"startDay\"])}\n";
    code(&studio, cx, source);
    assert_eq!(presses::apply(&studio, cx), None);
    let (bytes, _, depth, selected) = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!(depth, before.2 + 1);
    let step = selected.unwrap();
    let (setting, names) = saved(&studio, cx);
    assert_eq!(setting.code, source);
    assert_eq!(setting.seconds, 30);
    assert_eq!(setting.inputs[0].variable, id("start"));
    assert_eq!(setting.inputs[0].name, "startDay");
    assert_eq!(setting.inputs[0].ty, Scalar::Text);
    assert_eq!(setting.results[0].ty, Scalar::Integer);
    assert_eq!(names, ["Độ dài"]);
    let original = body(&studio, cx);
    assert_eq!(original[1]["action"], PYTHON_STEP.0);
    assert_eq!(original[1]["version"], PYTHON_STEP.1);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(fresh_document(&bytes), "Dates", w, c);
        s.document.editable_mut().unwrap().selected = Some(step.clone());
    });
    settle(cx);
    let reopened = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let node = draft.selected_node().unwrap();
        assert_eq!(
            RunSupport::of_node(draft.document(), node),
            RunSupport::WindowsOnly
        );
        snapshot(s)
    });
    click(cx, "saved-script-edit");
    assert!(cx.debug_bounds("script-try").is_none());
    studio.read_with(cx, |s, c| {
        assert!(s.script_wire(s.table_form().unwrap(), c).is_err());
    });
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), reopened);
    click(cx, "saved-script-edit");
    let changed = "output = {\"result\": len(input[\"startDay\"]) + 1}\n";
    code(&studio, cx, changed);
    assert_eq!(presses::apply(&studio, cx), None);
    let (_, _, depth, selected) = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!(depth, reopened.2 + 1);
    assert_eq!(selected, Some(step));
    assert_eq!(saved(&studio, cx).0.code, changed);
    let edited = body(&studio, cx);
    assert_eq!(edited[1]["outputs"], original[1]["outputs"]);
    assert_eq!(edited[1]["action"], PYTHON_STEP.0);
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(body(&studio, cx), original);
}

#[gpui::test]
fn python_can_save_and_reopen_without_outputs(app: &mut TestAppContext) {
    let (studio, cx) = python(app, Locale::En);
    presses::press(cx, "script-0-remove");
    code(&studio, cx, "pass\n");
    assert_eq!(presses::apply(&studio, cx), None);
    let (setting, names) = saved(&studio, cx);
    assert!(setting.results.is_empty() && names.is_empty());
    assert!(!setting.is_valid(), "JavaScript still requires an output");
    click(cx, "saved-script-edit");
    assert!(cx.debug_bounds("script-0-remove").is_none());
    code(&studio, cx, "# No outputs\npass\n");
    assert_eq!(presses::apply(&studio, cx), None);
    assert!(saved(&studio, cx).0.results.is_empty());
}

const NEXT_MONDAY: &str = "\
const day = new Date(input.startDay + 'T00:00:00Z');
while (day.getUTCDay() !== 1) day.setUTCDate(day.getUTCDate() + 1);
console.log('found', day.getUTCDate());
return { result: day.toISOString().slice(0, 10) };
";

#[gpui::test]
fn code_is_tried_with_a_real_value_and_becomes_one_step(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    let at = revision(&studio, cx);
    // Nothing runs until the user asks.
    wait(cx);
    assert!(cx.debug_bounds("script-answer").is_none());
    // The code that a new step starts with works.
    try_it(cx);
    let empty = vec![pair("result", "")];
    assert_eq!(answer(&studio, cx), (empty, vec![], None, false));

    // Only a value that is there for certain is offered, with a name for code.
    presses::press(cx, "script-add-input");
    choose(&studio, cx, part(1, Part::Column), 0);
    code(&studio, cx, NEXT_MONDAY);
    assert!(answer(&studio, cx).3, "the value is from before the change");
    // The keyboard is in the code, and this runs it.
    cx.simulate_keystrokes("ctrl-enter");
    wait(cx);
    let found = vec![pair("result", "2027-08-02")];
    let expected = (found, vec!["found 2".to_owned()], None, false);
    assert_eq!(answer(&studio, cx), expected);
    assert!(cx.debug_bounds("script-value-result").is_some());
    assert!(cx.debug_bounds("script-lines").is_some());
    assert_eq!(revision(&studio, cx), at, "a try changes nothing");

    fill_in(cx, "script-0-to", "First Monday");
    assert_eq!(presses::apply(&studio, cx), None);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    let (setting, names) = saved(&studio, cx);
    assert_eq!(setting.code, NEXT_MONDAY);
    assert_eq!(setting.inputs.len(), 1);
    assert_eq!(setting.inputs[0].name, "startDay");
    assert_eq!(setting.inputs[0].variable, id("start"));
    assert_eq!(names, ["First Monday"]);
    let title = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let step = draft.selected_node().unwrap();
        draft.localized_title(step, Locale::En).to_owned()
    });
    assert_eq!(title, "Run JavaScript");
    assert!(lens_uses(&studio, cx, "start").iter().any(|one| one.1));

    // The same step again: Apply changes nothing, and new code is one edit.
    assert!(presses::closed(cx));
    click(cx, "saved-script-edit");
    assert!(cx.debug_bounds("script-code").is_some());
    let same = revision(&studio, cx);
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(revision(&studio, cx), same);
    click(cx, "saved-script-edit");
    try_it(cx);
    let found = vec![pair("result", "2027-08-02")];
    assert_eq!(answer(&studio, cx).0, found);
    code(&studio, cx, "return { result: 'x' };");
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx).0.code, "return { result: 'x' };");
    assert_eq!(saved(&studio, cx).1, ["First Monday"]);
    // The step, its variable and the edit are two changes to take back.
    for _ in 0..2 {
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
    }
    let undone = studio.read_with(cx, |s, _| {
        let document = s.document.editable().unwrap().document().clone();
        (document.body().len(), document.variables().len())
    });
    assert_eq!(undone, (1, 2));
}

#[gpui::test]
fn a_fault_names_the_line_and_a_missing_result_is_one_press_away(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::Vi);
    code(
        &studio,
        cx,
        "const a = 1;\nthrow new Error('không có đơn');\n",
    );
    try_it(cx);
    let fault = answer(&studio, cx).2.unwrap();
    assert_eq!(fault, "Dòng 2: không có đơn");
    let caret = form(&studio, cx, |form, c| {
        form.script().unwrap().code().caret(c)
    });
    assert_eq!(caret, "const a = 1;\n".len());

    // The result that was there from the start gives way.
    code(
        &studio,
        cx,
        "return { orders: [{ code: 'A', total: 2 }, { code: 'B', total: 3 }] };",
    );
    try_it(cx);
    assert!(answer(&studio, cx).2.is_some());
    click(cx, "script-fix");
    wait(cx);
    let (values, _, fault, old) = answer(&studio, cx);
    assert_eq!((fault, old), (None, false));
    assert_eq!(values, [pair("orders", "2")]);
    assert!(cx.debug_bounds("script-table-total").is_some());
    // The columns that the try found are for the steps after this one.
    assert_eq!(presses::apply(&studio, cx), None);
    let (setting, names) = saved(&studio, cx);
    assert_eq!(names, ["orders"]);
    assert_eq!(setting.results[0].ty, Scalar::DataTable);
    assert_eq!(setting.results[0].columns, ["code", "total"]);

    // Other code may give other columns, so these are gone until the next try.
    click(cx, "saved-script-edit");
    code(&studio, cx, "return { orders: [{ code: 'A' }] };");
    assert_eq!(presses::apply(&studio, cx), None);
    assert!(saved(&studio, cx).0.results[0].columns.is_empty());
}

#[gpui::test]
fn code_that_waits_for_nothing_ends_with_words(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    code(&studio, cx, "await new Promise(() => {});");
    try_it(cx);
    let (values, _, fault, _) = answer(&studio, cx);
    assert!(values.is_empty());
    assert!(fault.unwrap().contains("await"));
    // The form goes on.
    code(&studio, cx, "return { result: 'ok' };");
    try_it(cx);
    assert_eq!(answer(&studio, cx).0, [pair("result", "ok")]);
}

#[gpui::test]
fn the_form_says_what_is_missing_and_goes_there(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    let at = revision(&studio, cx);
    presses::press(cx, "script-add-input");
    assert_eq!(presses::apply(&studio, cx), Some("Choose a value"));
    choose(&studio, cx, part(1, Part::Column), 0);
    fill_in(cx, "script-1-name", "2 days");
    assert!(presses::apply(&studio, cx).is_some());
    let focused = form(&studio, cx, |form, c| {
        form.script().unwrap().wrong_part(0, c).unwrap()
    });
    assert!(cx.update(|w, _| focused.is_focused(w)));
    fill_in(cx, "script-1-name", "days");
    // A name that the workflow has is not taken twice.
    fill_in(cx, "script-0-to", "never");
    assert_eq!(
        presses::apply(&studio, cx),
        Some("Something in this workflow has this name. Use another one.")
    );
    fill_in(cx, "script-0-to", "Found");
    code(&studio, cx, "  ");
    assert!(presses::apply(&studio, cx).is_some());
    let editor = form(&studio, cx, |form, c| {
        form.script().unwrap().editor_focus(c)
    });
    assert!(cx.update(|w, _| editor.is_focused(w)), "the code is empty");
    assert_eq!(revision(&studio, cx), at);
}

/// Enter, Tab, Backspace and Undo are for the code while it has the keyboard.
#[gpui::test]
fn the_keys_of_an_editor_work_in_the_code(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    let text = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, c| {
            s.table_form().unwrap().script().unwrap().code().text(c)
        })
    };
    code(&studio, cx, "");
    cx.simulate_input("ab");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("cd");
    cx.simulate_keystrokes("backspace");
    settle(cx);
    assert_eq!(text(cx), "ab\nc");
    cx.simulate_keystrokes("home tab");
    settle(cx);
    assert!(text(cx).ends_with(" c") || text(cx).ends_with("\tc"));
    cx.simulate_keystrokes("ctrl-a delete");
    settle(cx);
    assert_eq!(text(cx), "");
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert!(text(cx).starts_with("ab\n"));
    assert!(studio.read_with(cx, |s, _| s.table_form().is_some()));
}

#[gpui::test]
fn escape_leaves_the_code_before_it_closes_the_form(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    let at = revision(&studio, cx);
    let editor = form(&studio, cx, |form, c| {
        form.script().unwrap().editor_focus(c)
    });
    // The form opens in the code.
    assert!(cx.update(|w, _| editor.is_focused(w)));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.table_form().is_some()));
    assert!(!cx.update(|w, _| editor.is_focused(w)));
    // The keyboard is on Try now.
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    wait(cx);
    assert_eq!(answer(&studio, cx).0, [pair("result", "")]);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(studio.read_with(cx, |s, _| s.table_form().is_none()));
    assert_eq!(revision(&studio, cx), at);
}

#[gpui::test]
fn the_buttons_stay_in_a_small_window(app: &mut TestAppContext) {
    let (_, cx) = opened(app, Locale::Vi);
    for (width, height) in SIZES {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        for selector in ["cancel-insert", "table-form-apply"] {
            let at = cx.debug_bounds(selector).expect(selector);
            assert!(at.right() <= px(width) && at.bottom() <= px(height));
        }
    }
}

/// Code gets the rows of a file that the step before it reads.
#[gpui::test]
fn code_reads_the_rows_of_the_steps_before_it(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, "Order,Amount\nA-1,1500\nA-2,20\n").unwrap();
    let (studio, cx) = with_file(app, &path);
    add_step(cx, Locale::En);
    presses::press(cx, "script-add-input");
    choose(&studio, cx, part(1, Part::Column), 0);
    code(
        &studio,
        cx,
        "const sum = input.orders.reduce((all, row) => all + Number(row['Amount']), 0);\n\
         return { result: String(sum) };",
    );
    try_it(cx);
    let (values, _, fault, _) = answer(&studio, cx);
    assert_eq!((values, fault), (vec![pair("result", "1520")], None));
}

/// A result without rows has no columns to show, so the columns of the try
/// before it stay. Other code has none until it gives rows.
#[gpui::test]
fn a_try_without_rows_keeps_the_columns_of_the_same_code(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    code(&studio, cx, "return { orders: [{ code: 'A' }] };");
    try_it(cx);
    click(cx, "script-fix");
    wait(cx);
    let sometimes = "return { orders: Math.random() < 0.5 ? [{ code: 'A' }] : [] };";
    code(&studio, cx, sometimes);
    for rows in ["1", "0"] {
        let seen = (0..60).any(|_| {
            try_it(cx);
            answer(&studio, cx).0 == [pair("orders", rows)]
        });
        assert!(seen, "{rows}");
    }
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx).0.results[0].columns, ["code"]);

    click(cx, "saved-script-edit");
    code(&studio, cx, "return { orders: [] };");
    try_it(cx);
    assert_eq!(presses::apply(&studio, cx), None);
    assert!(saved(&studio, cx).0.results[0].columns.is_empty());
}

#[gpui::test]
fn code_and_access_note_fit_beside_settings(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (_studio, cx) = opened(app, locale);
        for (width, height) in [(1024., 700.), (1920., 1080.)] {
            cx.simulate_resize(size(px(width), px(height)));
            settle(cx);
            let code = cx.debug_bounds("script-code").unwrap();
            let settings = cx.debug_bounds("table-form-settings").unwrap();
            let note = cx.debug_bounds("script-rights").unwrap();
            let run = cx.debug_bounds("script-try").unwrap();
            assert!(code.size.width > settings.size.width);
            assert!(note.right() <= code.right() && note.bottom() <= code.top());
            assert!(run.top() >= code.bottom() && run.bottom() <= px(height));
        }
    }
}

#[gpui::test]
fn form_switch_javascript_dirty_discard_goes_to_the_pressed_step(app: &mut TestAppContext) {
    let (studio, cx) = switch_from_script(app);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    code(&studio, cx, "return { result: 'changed' };");
    let focus = form(&studio, cx, |f, c| f.script().unwrap().editor_focus(c));
    press_step_for_switch(&studio, cx, "trim");
    assert!(cx.debug_bounds("form-leave-question").is_some());
    click(cx, "form-keep");
    assert!(cx.update(|w, _| focus.is_focused(w)));
    form(&studio, cx, |f, c| {
        assert_eq!(
            f.script().unwrap().code().text(c),
            "return { result: 'changed' };"
        );
    });
    press_step_for_switch(&studio, cx, "trim");
    click(cx, "form-discard");
    assert!(presses::closed(cx));
    let after = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!((after.0, after.1, after.2), (before.0, before.1, before.2));
    assert_eq!(after.3, Some(id("trim")));
}

#[gpui::test]
fn form_switch_javascript_protects_a_changed_result_binding(app: &mut TestAppContext) {
    let (studio, cx) = switch_from_script(app);
    assert_eq!(presses::apply(&studio, cx), None);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    click(cx, "saved-script-edit");
    choose(&studio, cx, Open::Rule(0, Part::Value(0)), 1);
    press_step_for_switch(&studio, cx, "trim");
    assert!(cx.debug_bounds("form-leave-question").is_some());
    click(cx, "form-discard");
    assert!(presses::closed(cx));
    let after = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!((after.0, after.2), (before.0, before.2));
    assert_eq!(after.3, Some(id("trim")));
}

fn switch_from_script(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = opened(app, Locale::En);
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().view = View::Steps;
        c.notify();
    });
    settle(cx);
    (studio, cx)
}

#[gpui::test]
fn form_switch_javascript_keeps_recreated_result_name(app: &mut TestAppContext) {
    let (studio, cx) = switch_from_script(app);
    assert_eq!(presses::apply(&studio, cx), None);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    click(cx, "saved-script-edit");
    click(cx, "script-0-remove");
    click(cx, "script-add-result");
    fill_in(cx, "script-1-to", "Another result");
    press_step_for_switch(&studio, cx, "trim");
    assert!(cx.debug_bounds("form-leave-question").is_some());
    click(cx, "form-discard");
    let after = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!((after.0, after.1, after.2), (before.0, before.1, before.2));
    assert_eq!(after.3, Some(id("trim")));
}

#[gpui::test]
fn form_switch_javascript_closes_after_restoring_output(app: &mut TestAppContext) {
    let (studio, cx) = switch_from_script(app);
    assert_eq!(presses::apply(&studio, cx), None);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    click(cx, "saved-script-edit");
    choose(&studio, cx, Open::Rule(0, Part::Reading), 1);
    choose(&studio, cx, Open::Rule(0, Part::Reading), 0);
    choose(&studio, cx, Open::Rule(0, Part::Value(0)), 2);
    press_step_for_switch(&studio, cx, "trim");
    assert!(presses::closed(cx));
    let after = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!((after.0, after.1, after.2), (before.0, before.1, before.2));
    assert_eq!(after.3, Some(id("trim")));
}

#[gpui::test]
fn form_switch_javascript_closes_after_restoring_new_defaults(app: &mut TestAppContext) {
    let (studio, cx) = switch_from_script(app);
    let original = form(&studio, cx, |f, c| f.script().unwrap().code().text(c));
    let before = studio.read_with(cx, |s, _| snapshot(s));
    code(&studio, cx, "return { result: 'changed' };");
    code(&studio, cx, &original);
    press_step_for_switch(&studio, cx, "trim");
    assert!(presses::closed(cx));
    let after = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!((after.0, after.1, after.2), (before.0, before.1, before.2));
    assert_eq!(after.3, Some(id("trim")));
}

#[gpui::test]
fn form_switch_javascript_keep_falls_back_after_the_focused_field_is_removed(
    app: &mut TestAppContext,
) {
    let (studio, cx) = switch_from_script(app);
    fill_in(cx, "script-0-to", "Another result");
    let former = cx.update(|w, c| w.focused(c).unwrap());
    press_step_for_switch(&studio, cx, "trim");
    assert!(cx.debug_bounds("form-leave-question").is_some());
    click(cx, "script-0-remove");
    assert!(!cx.update(|w, _| former.is_rendered(w)));
    click(cx, "form-keep");
    assert!(cx.debug_bounds("form-leave-question").is_none());
    assert!(cx.update(|w, c| {
        w.focused(c)
            .is_some_and(|f| f.is_rendered(w) && f != former)
    }));
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn mounted_wave_python(app: &mut TestAppContext) {
    let _renderer = crate::ui::form_controls::field::gallery::renderer(app);
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = python(app, locale);
        let before = revision(&studio, cx);
        presses::press(cx, "script-add-input");
        choose(&studio, cx, part(1, Part::Column), 0);
        choose(&studio, cx, part(0, Part::Reading), 1);
        fill_in(
            cx,
            "script-0-to",
            if locale == Locale::En { "Day" } else { "Ngày" },
        );
        code(
            &studio,
            cx,
            "date = input[\"startDay\"].strip()\nyear, month, day = date.split(\"-\")\n\noutput = {\"result\": int(day)}\n",
        );
        assert!(cx.debug_bounds("script-code").is_some());
        crate::ui::form_controls::field::gallery::draw(cx);
        let edge = cx.debug_bounds("table-form-apply").unwrap().right();
        for id in [
            "script-add-input",
            "script-add-result",
            "script-0-remove",
            "script-1-remove",
        ] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert_eq!(bounds.center().x + px(6.), edge, "{id}");
        }
        crate::studio::capture_wave_three(&studio, cx, "python", locale);
        assert_eq!(revision(&studio, cx), before);
    }
}
