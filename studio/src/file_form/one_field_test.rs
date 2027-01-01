//! What a person reads and answers in the form of an action.
use super::*;
use crate::catalog::{ENTRIES, words};
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }
    cx.run_until_parked();
}

/// A list fades out for a moment.
fn list_has_closed(cx: &mut VisualTestContext) {
    frame(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    frame(cx);
}

/// Two typed texts, a question with two arms, and a step after it.
fn open(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    open_workflow(
        app,
        locale,
        include_bytes!("../fixtures/order-check.lwflow"),
    )
}

fn open_workflow<'a>(
    app: &'a mut TestAppContext,
    locale: Locale,
    flow: &[u8],
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(gpui::size(px(1920.), px(1080.)));
    let Ok(OpenedWorkflow::Editable(flow)) = decode(flow) else {
        panic!("the sample stays editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        s.locale = locale;
        let draft = Document::Editable(Box::new(Draft::new(flow)));
        s.replace_document(draft, "Order check", w, c);
        w.activate_window();
        c.notify();
    });
    frame(cx);
    (studio, cx)
}

#[gpui::test]
fn variable_lists_keep_braces_that_belong_to_the_name(app: &mut TestAppContext) {
    let mut flow: serde_json::Value =
        serde_json::from_slice(include_bytes!("../fixtures/order-check.lwflow")).unwrap();
    flow["variables"][1]["name"] = "{Shop}".into();
    let bytes = serde_json::to_vec(&flow).unwrap();
    let (studio, cx) = open_workflow(app, Locale::En, &bytes);
    let mut tested = 0;
    for entry in ENTRIES.iter().filter(|entry| entry.can_insert()) {
        if add(&studio, cx, (entry.id, entry.version)) {
            tested += studio.read_with(cx, |studio, _| {
                let Phase::Bindings(form) = &studio.picker.as_ref().unwrap().phase else {
                    unreachable!();
                };
                let mut menus = 0;
                for (at, row) in form.rows.iter().enumerate() {
                    let index = |id| row.choices.iter().position(|(key, _)| key.as_str() == id);
                    let (Some(plain), Some(braced)) = (index("n"), index("k")) else {
                        continue;
                    };
                    let choices = studio.offered(form, at, Locale::En);
                    let words = |index| {
                        choices
                            .iter()
                            .find(|(pick, _)| *pick == one_field::Picked::Data(index))
                            .map(|(_, label)| label.as_ref())
                    };
                    if let (Some(plain), Some(braced)) = (words(plain), words(braced)) {
                        assert_eq!(
                            (plain, braced),
                            ("Shop", "{Shop}"),
                            "{} {}",
                            entry.id,
                            row.field.key
                        );
                        menus += 1;
                    }
                }
                menus
            });
        }
        studio.update_in(cx, |s, w, c| s.cancel_picker(w, c));
        frame(cx);
    }
    assert!(tested > 1);

    assert!(add(&studio, cx, ("text.replace", 1)));
    cx.simulate_keystrokes("tab enter");
    frame(cx);
    let position = studio.read_with(cx, |studio, _| {
        let Phase::Bindings(form) = &studio.picker.as_ref().unwrap().phase else {
            unreachable!();
        };
        assert!(form.list_is_open(0));
        studio
            .offered(form, 0, Locale::En)
            .iter()
            .position(|(_, words)| words.as_ref() == "{Shop}")
            .unwrap()
    });
    cx.simulate_keystrokes("home");
    for _ in 0..position {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter");
    list_has_closed(cx);
    form(&studio, cx, |form, _| {
        let (id, _) = form.rows[0].selected().unwrap();
        assert_eq!(id.as_str(), "k");
    });
    assert!(cx.debug_bounds("field-words {Shop}").is_some());
}

#[gpui::test]
fn optional_defaults_keep_a_keyboard_control(app: &mut TestAppContext) {
    let (studio, cx) = open(app, Locale::En);
    let mut tested = 0;
    for entry in ENTRIES.iter().filter(|entry| entry.can_insert()) {
        if add(&studio, cx, (entry.id, entry.version)) {
            tested += form(&studio, cx, |form, c| {
                let controls = form.controls(c);
                let mut found = 0;
                for row in &form.rows {
                    if !row.field.required && row.fixed_choices() == 1 && row.choices.is_empty() {
                        assert!(
                            controls.contains(&row.focus),
                            "{} {}",
                            entry.id,
                            row.field.key
                        );
                        found += 1;
                    }
                }
                found
            });
        }
        studio.update_in(cx, |s, w, c| s.cancel_picker(w, c));
        frame(cx);
    }
    assert!(tested > 0);
}

#[gpui::test]
fn saved_encoding_can_choose_the_default_or_explicit_utf8_with_the_keyboard(
    app: &mut TestAppContext,
) {
    use serde_json::json;

    let workflow = json!({
        "schema_version":1,"workflow_id":"encoding","name":"Encoding","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"out","name":"Saved file","type":"FilePath","scope":"output"}],
        "body":[{"id":"write","kind":"action","action":"file.write_text","version":1,
            "inputs":{
                "path":{"kind":"literal","value":{"type":"FilePath","value":"note.txt"}},
                "text":{"kind":"literal","value":{"type":"Text","value":"Hi"}},
                "collision":{"kind":"literal","value":{"type":"Text","value":"fail_if_exists"}}
            },
            "outputs":{"file":"out"}}]
    });
    let (studio, cx) = open_workflow(app, Locale::En, &serde_json::to_vec(&workflow).unwrap());
    studio.update_in(cx, |s, _, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("write").unwrap());
        c.notify();
    });
    frame(cx);
    let (at, focus) = form(&studio, cx, |form, c| {
        assert!(form.of_step());
        let at = form
            .rows
            .iter()
            .position(|row| row.field.key == "encoding")
            .unwrap();
        let row = &form.rows[at];
        assert!(form.controls(c).contains(&row.focus));
        assert_eq!(
            row.fixed_title(form.entry.id, 0, Locale::En),
            "Default (UTF-8)"
        );
        assert_eq!(row.fixed_title(form.entry.id, 1, Locale::En), "UTF-8");
        (at, row.focus.clone())
    });
    cx.update(|w, c| {
        assert!(focus.is_rendered(w));
        w.focus(&focus, c);
    });
    frame(cx);
    let staged = |cx: &mut VisualTestContext| {
        form(&studio, cx, |form, c| {
            let Change::Input { key, value } = form.rows[at].change(Locale::En, c).unwrap() else {
                panic!("expected an encoding change");
            };
            assert_eq!(key, "encoding");
            value
        })
    };
    assert_eq!(staged(cx), None);
    for (key, value) in [("end", Some(Input::Text("utf-8".into()))), ("home", None)] {
        assert!(cx.update(|w, _| focus.is_focused(w)));
        cx.simulate_keystrokes("enter");
        frame(cx);
        assert!(form(&studio, cx, |form, _| form.list_is_open(at)));
        cx.simulate_keystrokes(&format!("{key} enter"));
        list_has_closed(cx);
        assert_eq!(staged(cx), value);
    }
}

/// Open the form that adds this action after the last step.
fn add(studio: &Entity<Studio>, cx: &mut VisualTestContext, (id, version): (&str, u32)) -> bool {
    let entry = crate::catalog::registered_entry(id, version).expect("the action is there");
    studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("b").unwrap());
        let target = draft.target_after_selection();
        s.stage_entry(entry, target, w, c);
    });
    frame(cx);
    studio.read_with(cx, |s, _| {
        let phase = s.picker.as_ref().map(|picker| &picker.phase);
        matches!(phase, Some(Phase::Bindings(_)))
    })
}

#[track_caller]
fn form<R>(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&BindingForm, &App) -> R,
) -> R {
    studio.read_with(cx, |s, c| match &s.picker.as_ref().unwrap().phase {
        Phase::Bindings(form) => read(form, c),
        _ => panic!("a form with fields"),
    })
}

fn step(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> serde_json::Value {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let id = draft.selected.as_ref().unwrap().as_str().to_owned();
        let flow: serde_json::Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
        let mut body = flow["body"].as_array().unwrap().iter();
        body.find(|step| step["id"] == id.as_str())
            .expect("the new step")
            .clone()
    })
}

/// A label stands alone, and an example is never the label again.
#[test]
fn every_field_has_words_that_a_person_understands() {
    let technical = [
        "operand",
        "FilePath",
        "FolderPath",
        "Record",
        "DataTable",
        "destination",
        "integer",
        "Optional",
        "toán hạng",
        "tùy chọn",
        "đích",
    ];
    for entry in ENTRIES.iter().filter(|entry| entry.uses_binding_form()) {
        for locale in [Locale::En, Locale::Vi] {
            let title = locale.label(entry.title);
            assert!(title.chars().count() <= 32, "{title} fits in the head");
            for field in entry.fields() {
                let name = format!("{} {}", entry.id, field.key);
                let label = words::label(entry.id, field);
                let label = locale.label(label.unwrap_or_else(|| panic!("{name}: no words")));
                let first = label.chars().next().unwrap();
                assert!(!first.is_lowercase(), "{name}: {label}");
                for word in technical {
                    assert!(!label.contains(word), "{name}: {label}");
                }
                if let Some(example) = words::example(entry.id, field) {
                    let example = locale.label(example);
                    let (_, told) = example.split_once(": ").expect("an example says so");
                    assert_ne!(told, label, "{name}");
                }
            }
        }
    }
}

/// A new step starts with the usual answers. Where there is none, the field
/// asks for one.
#[gpui::test]
fn a_choice_has_an_answer_or_asks_for_one(app: &mut TestAppContext) {
    let (studio, cx) = open(app, Locale::En);
    let mut choices = 0;
    for entry in ENTRIES.iter().filter(|entry| entry.can_insert()) {
        if !add(&studio, cx, (entry.id, entry.version)) {
            studio.update_in(cx, |s, w, c| s.cancel_picker(w, c));
            frame(cx);
            continue;
        }
        choices += form(&studio, cx, |form, c| {
            let mut seen = 0;
            for row in &form.rows {
                let name = format!("{} {}", entry.id, row.field.key);
                if let Some(input) = row.shown_input() {
                    let hint = input.read(c).placeholder();
                    let label = form_label(form.entry, row.field, Locale::En);
                    assert_ne!(hint, label, "{name}: the hint is the label");
                    continue;
                }
                if row.field.role != FieldRole::Input || row.fixed_choices() == 0 {
                    continue;
                }
                seen += 1;
                let words = row.fixed_title(form.entry.id, row.index, Locale::En);
                let optional = !row.field.required
                    && (words == "Not set"
                        || saved_file_write_text_path::is_encoding_field(row.field)
                            && words == "Default (UTF-8)");
                assert!(
                    row.index > 0 || words == "Choose" || optional,
                    "{name}: {words}"
                );
            }
            seen
        });
        studio.update_in(cx, |s, w, c| s.cancel_picker(w, c));
        frame(cx);
    }
    assert!(choices > 10, "{choices}");
}

/// Data takes the place of the text from a list, and the text comes back.
#[gpui::test]
fn data_is_chosen_from_a_list_in_the_field(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = open(app, locale);
        assert!(add(&studio, cx, ("text.replace", 1)));
        cx.simulate_input("typed");
        // The button in the text comes right after it.
        cx.simulate_keystrokes("tab enter");
        frame(cx);
        assert!(form(&studio, cx, |form, _| form.list_is_open(0)));
        cx.simulate_keystrokes("escape");
        list_has_closed(cx);
        assert!(form(&studio, cx, |form, _| !form.list_open()
            && form.rows[0].is_typed()));
        let focus = form(&studio, cx, |form, _| form.rows[0].focus.clone());
        assert!(cx.update(|w, _| focus.is_focused(w)), "back at the button");
        cx.simulate_keystrokes("enter");
        frame(cx);
        assert!(form(&studio, cx, |form, _| form.list_is_open(0)), "again");
        cx.simulate_keystrokes("down");
        frame(cx);
        assert!(form(&studio, cx, |form, _| form.list_is_open(0)));
        cx.simulate_keystrokes("enter");
        list_has_closed(cx);
        let chosen = form(&studio, cx, |form, _| {
            form.rows[0]
                .selected()
                .map(|(id, _)| id.as_str().to_owned())
        });
        assert!(chosen.is_some(), "data from an earlier step");
        // The last line of the list goes back to what was typed.
        cx.simulate_keystrokes("enter");
        frame(cx);
        cx.simulate_keystrokes("end enter");
        list_has_closed(cx);
        form(&studio, cx, |form, c| {
            assert!(form.rows[0].is_typed());
            assert_eq!(form.rows[0].literal().unwrap().read(c).value(), "typed");
        });
        // "{" in an empty field opens the same list.
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input("{");
        frame(cx);
        form(&studio, cx, |form, c| {
            assert!(form.list_is_open(0));
            assert_eq!(form.rows[0].shown_input().unwrap().read(c).value(), "");
        });
    }
}

/// An optional field is not set while it is empty. Nobody has to say so.
#[gpui::test]
fn an_optional_field_is_set_by_typing(app: &mut TestAppContext) {
    let (studio, cx) = open(app, Locale::En);
    for (typed, saved) in [("vi-VN", true), ("", false)] {
        assert!(add(&studio, cx, ("date.format", 1)));
        cx.simulate_input("2027-01-31");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("dd/MM/yyyy");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("en-US");
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(typed);
        cx.simulate_keystrokes("enter");
        frame(cx);
        let step = step(&studio, cx);
        assert_eq!(step["action"], "date.format");
        assert_eq!(step["inputs"]["locale"].is_object(), saved, "{step}");
        cx.simulate_keystrokes("ctrl-z");
        frame(cx);
    }
}

/// Days are the only unit, so the form asks for a number of days and no more.
#[gpui::test]
fn days_are_added_with_one_number(app: &mut TestAppContext) {
    let (studio, cx) = open(app, Locale::En);
    assert!(add(&studio, cx, ("date.add", 1)));
    cx.simulate_input("2027-01-31");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("7");
    cx.simulate_keystrokes("enter");
    frame(cx);
    let step = step(&studio, cx);
    assert_eq!(step["action"], "date.add");
    assert_eq!(step["inputs"]["unit"]["value"]["value"], "day", "{step}");
}

/// One number and one unit. Another unit keeps the number.
#[gpui::test]
fn a_wait_counts_seconds_until_another_unit_is_chosen(app: &mut TestAppContext) {
    let (studio, cx) = open(app, Locale::En);
    for (keys, saved) in [("", "5000"), ("tab enter down enter", "300000")] {
        assert!(add(&studio, cx, ("system.wait", 2)));
        cx.simulate_input("5");
        for key in keys.split_whitespace() {
            cx.simulate_keystrokes(key);
            frame(cx);
        }
        let press = studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().submit.clone());
        cx.update(|w, c| w.focus(&press, c));
        cx.simulate_keystrokes("enter");
        frame(cx);
        let wait = step(&studio, cx);
        assert_eq!(wait["action"], "system.wait");
        assert!(wait.to_string().contains(saved), "{wait}");
        cx.simulate_keystrokes("ctrl-z");
        frame(cx);
    }
}

#[test]
fn every_saved_binding_resolves_the_declared_name_even_when_keys_are_shared() {
    let declarations = ["Shop", "{Shop}", "{{Shop}}"].map(|name| Variable {
        id: Id::new(match name {
            "Shop" => "plain",
            "{Shop}" => "braced",
            _ => "twice",
        })
        .unwrap(),
        name: name.into(),
        ty: lensweft_editor::Scalar::Text,
        scope: Scope::Local,
    });
    let names = name_counts(&declarations);
    for entry in ENTRIES.iter() {
        for field in entry.fields() {
            let mut bindings = Bindings::default();
            let output = field.role == FieldRole::Output;
            bindings.inputs.insert(
                field.key.into(),
                Input::Variable(declarations[usize::from(!output)].id.clone()),
            );
            bindings.outputs.insert(
                field.key.into(),
                declarations[usize::from(output)].id.clone(),
            );
            let declaration = bound_variable(&bindings, field, &declarations).unwrap();
            assert_eq!(
                variable_label(declaration, &names),
                "{Shop}",
                "{}@{} {}",
                entry.id,
                entry.version,
                field.key
            );
        }
    }
}
