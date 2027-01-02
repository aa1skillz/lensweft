//! The form of a saved step, for every action that can be added.
use super::*;
use crate::studio::bind_keys;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::WorkflowDraft;

#[allow(dead_code, reason = "shared with the runtime's test over the catalog")]
// The root workspace formats this file, by its own edition.
#[rustfmt::skip]
#[path = "../../../crates/lensweft-runtime/tests/steps/mod.rs"]
mod steps;

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
    cx.run_until_parked();
}

/// The step filled in as a person could, at the end of a workflow.
fn sample(entry: &Entry) -> Option<WorkflowDraft> {
    let empty = steps::workflow(vec![]);
    steps::add(&empty, entry.id, entry.version, "step")
        .or_else(|| steps::add(&steps::ready(), entry.id, entry.version, "step"))
}

#[test]
fn examples_for_closed_options_pass_runtime_admission() {
    use lensweft_catalog::Choices;
    use lensweft_editor::WorkflowDocument;
    use lensweft_runtime::runtime_v1::check;

    let mut rejected = Vec::new();
    let mut offered = 0;
    for entry in crate::catalog::ENTRIES.iter() {
        for field in entry.fields() {
            let closed = matches!(field.choices, Choices::Known(_))
                || matches!(
                    (entry.id, field.key),
                    ("date.parse", "timezone" | "format")
                        | ("date.format", "locale" | "format")
                        | ("date.add", "unit")
                        | ("file.read_text", "encoding")
                );
            if !closed {
                continue;
            }
            let example = crate::catalog::words::example(entry.id, field);
            if example.is_none()
                && !matches!(
                    (entry.id, field.key),
                    ("date.parse", "timezone") | ("date.format", "locale")
                )
            {
                continue;
            }
            let workflow = sample(entry).expect("a complete step for the example");
            let document = workflow.editor().document();
            let Some(Node::Action {
                action: Action::Catalog(saved),
                ..
            }) = document.body().last()
            else {
                panic!("expected a saved catalog action for {}", entry.id);
            };
            for locale in [Locale::En, Locale::Vi] {
                let mut bindings = saved.bindings().clone();
                if let Some(example) = example {
                    let words = locale.label(example);
                    let (_, value) = words.split_once(": ").unwrap();
                    bindings
                        .inputs
                        .insert(field.key.into(), Input::Text(value.to_owned()));
                } else {
                    bindings.inputs.remove(field.key);
                }
                let mut body = document.body().to_vec();
                let Some(Node::Action { id, action, .. }) = body.last_mut() else {
                    panic!("expected a step for the example");
                };
                let example_step = id.clone();
                *action = Action::catalog(entry.id, entry.version, bindings).unwrap();
                let candidate = WorkflowDocument::with_variables(
                    document.id().clone(),
                    document.revision(),
                    body,
                    document.variables().to_vec(),
                )
                .unwrap();
                for finding in check(&candidate, &[], true) {
                    if finding.node.as_ref().is_none_or(|id| id == &example_step) {
                        rejected.push((entry.id, field.key, locale, finding.failure));
                    }
                }
                offered += 1;
            }
        }
    }
    assert!(offered >= 12);
    assert!(rejected.is_empty(), "{rejected:?}");
}

fn show(studio: &Entity<Studio>, cx: &mut VisualTestContext, workflow: WorkflowDraft) {
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("step").unwrap());
        s.replace_document(Document::Editable(Box::new(draft)), "Steps", w, c);
        w.activate_window();
        c.notify();
    });
    frame(cx);
}

/// Nothing in these can be chosen again in the form that adds them: the name of
/// the workbook value, and a typed path where the form takes a value only.
const ONLY_SHOWN: [&str; 2] = ["file.rename version 2", "excel.create version 1"];

/// What `sample` cannot fill in by itself. Their forms have tests of their own.
const NO_SAMPLE: [&str; 15] = [
    "desktop.wait version 1",
    "browser.back version 1",
    "browser.forward version 1",
    "browser.reload version 1",
    "excel.close version 1",
    "var.set version 3",
    "script.javascript version 2",
    "script.python version 2",
    "data.join version 3",
    "control.if version 1",
    "control.for_each version 1",
    "control.try version 1",
    "control.stop version 1",
    "control.break version 1",
    "control.continue version 1",
];

#[gpui::test]
fn the_form_of_every_saved_step_has_its_settings(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1366.), px(768.)));
    let (mut only_shown, mut no_sample) = (Vec::new(), Vec::new());
    for entry in crate::catalog::ENTRIES.iter() {
        let name = format!("{} version {}", entry.id, entry.version);
        let Some(workflow) = sample(entry) else {
            no_sample.push(name);
            continue;
        };
        show(&studio, cx, workflow);
        let bytes = |s: &Studio| s.document.editable().unwrap().workflow_bytes();
        let before = studio.read_with(cx, |s, _| bytes(s));
        // The panel shows its form by itself.
        if !studio.read_with(cx, |s, _| s.shows_step_form()) {
            assert!(cx.debug_bounds("step-only-shown").is_some(), "{name}");
            only_shown.push(name);
            continue;
        }
        frame(cx);
        studio.update_in(cx, |s, w, c| {
            let picker = s.picker.as_ref().unwrap();
            assert!(!picker.adds() && !picker.changed(c), "{name} is as saved");
            // Even when it is asked to, the form changes nothing.
            s.submit(w, c);
            let error = s.picker.as_ref().and_then(|picker| picker.error);
            assert_eq!(error, None, "{name}");
            assert!(bytes(s) == before, "{name} stays as saved");
        });
    }
    assert_eq!(only_shown, ONLY_SHOWN);
    assert_eq!(no_sample, NO_SAMPLE);
}

fn bound(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1366.), px(768.)));
    (studio, cx)
}

/// The form that adds this action after the first step of the order sample.
fn adding(studio: &Entity<Studio>, cx: &mut VisualTestContext, (id, version): (&'static str, u32)) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let sample = include_bytes!("../fixtures/order-check.lwflow");
    let Ok(OpenedWorkflow::Editable(flow)) = decode(sample) else {
        panic!("the sample stays editable");
    };
    let entry = crate::catalog::registered_entry(id, version).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        let mut draft = Draft::new(flow);
        draft.selected = Some(Id::new("b").unwrap());
        s.replace_document(Document::Editable(Box::new(draft)), "Order check", w, c);
        w.activate_window();
        let target = s.document.editable().unwrap().target_after_selection();
        s.stage_entry(entry, target, w, c);
    });
    frame(cx);
}

fn form<T>(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    read: impl FnOnce(&BindingForm, &App) -> T,
) -> T {
    studio.read_with(cx, |s, c| match &s.picker.as_ref().unwrap().phase {
        Phase::Bindings(form) => read(form, c),
        _ => panic!("the form of an action"),
    })
}

fn undo_depth(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().undo_depth()
    })
}

fn into_text(studio: &Entity<Studio>, cx: &mut VisualTestContext, row: usize) {
    let text = form(studio, cx, |form, c| {
        form.rows[row].literal().unwrap().focus_handle(c)
    });
    cx.update(|w, c| w.focus(&text, c));
    frame(cx);
}

#[gpui::test]
fn a_brace_or_alt_b_in_a_text_field_chooses_data(app: &mut TestAppContext) {
    let (studio, cx) = bound(app);
    for (typed, keys, data) in [("", "{", true), ("", "alt-b", true), ("a", "{", false)] {
        adding(&studio, cx, ("text.trim", 1));
        assert!(form(&studio, cx, |form, _| !form.rows[0]
            .choices
            .is_empty()));
        into_text(&studio, cx, 0);
        cx.simulate_input(typed);
        frame(cx);
        if keys == "{" {
            cx.simulate_input(keys);
        } else {
            cx.simulate_keystrokes(keys);
        }
        frame(cx);
        let text = form(&studio, cx, |form, c| {
            let text = form.rows[0].literal();
            text.map(|text| text.read(c).value().to_owned())
        });
        // In the middle of a text it is a character as any other.
        let kept = match data {
            true => String::new(),
            false => format!("{typed}{keys}"),
        };
        assert_eq!(text, Some(kept), "{typed:?} then {keys}");
        assert_eq!(form(&studio, cx, |form, _| form.list_open()), data);
        cx.simulate_keystrokes("escape escape escape");
        frame(cx);
    }
}

#[gpui::test]
fn a_new_step_can_keep_its_result_in_a_value_that_is_there(app: &mut TestAppContext) {
    let (studio, cx) = bound(app);
    adding(&studio, cx, ("text.trim", 1));
    into_text(&studio, cx, 0);
    cx.simulate_input("some text");
    frame(cx);
    let values = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            draft.document().variables().len()
        })
    };
    let before = values(&studio, cx);
    let there = form(&studio, cx, |form, _| form.values_there());
    assert!(!there.is_empty());
    let switch = cx.debug_bounds("r4-switch-result-destination").unwrap();
    cx.simulate_click(switch.center(), gpui::Modifiers::default());
    frame(cx);
    assert!(form(&studio, cx, |form, _| form.list_open()));
    // Pointer-opened menus start without a highlighted item.
    cx.simulate_keystrokes("down enter");
    frame(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    frame(cx);
    let own = form(&studio, cx, |form, _| {
        form.rows.last().unwrap().active_local().is_some()
    });
    assert!(!own, "a value that is there is chosen");
    let add = cx.debug_bounds("commit-insert").unwrap();
    cx.simulate_click(add.center(), gpui::Modifiers::default());
    frame(cx);
    assert_eq!(undo_depth(&studio, cx), 1);
    assert_eq!(values(&studio, cx), before, "no value was made");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(step),
            ..
        }) = draft.selected_node()
        else {
            panic!("the new step is chosen");
        };
        let result = step.bindings().outputs.values().next().unwrap();
        assert!(there.contains(result));
    });
}

#[gpui::test]
fn save_as_activation_commits_the_displayed_existing_id(app: &mut TestAppContext) {
    let (studio, cx) = bound(app);
    for (locale, key) in [Locale::En, Locale::Vi]
        .into_iter()
        .flat_map(|locale| ["space", "enter"].map(|key| (locale, key)))
    {
        studio.update(cx, |s, _| s.locale = locale);
        adding(&studio, cx, ("text.trim", 1));
        into_text(&studio, cx, 0);
        cx.simulate_input("  Order  ");
        let name = form(&studio, cx, |form, c| {
            form.rows
                .last()
                .unwrap()
                .active_local()
                .unwrap()
                .name
                .focus_handle(c)
        });
        cx.update(|w, c| w.focus(&name, c));
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Temporary");
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes(key);
        frame(cx);
        let shown = form(&studio, cx, |form, _| {
            let row = form.rows.last().unwrap();
            assert!(row.active_local().is_none() && !form.list_open(), "{key}");
            row.selected().unwrap().0.clone()
        });
        cx.simulate_keystrokes("tab");
        let add = cx.debug_bounds("commit-insert").unwrap();
        cx.simulate_click(add.center(), gpui::Modifiers::default());
        frame(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Some(Node::Action {
                action: Action::Catalog(step),
                ..
            }) = draft.selected_node()
            else {
                panic!("the new step is chosen");
            };
            assert_eq!(step.bindings().outputs.get("text"), Some(&shown));
            assert!(
                !draft
                    .document()
                    .variables()
                    .iter()
                    .any(|v| v.name == "Temporary")
            );
            assert_eq!(draft.editor().undo_depth(), 1);
        });
    }
}

/// It declared the value for its result twice, so nothing could be added.
#[gpui::test]
fn an_http_request_is_added_with_its_own_result(app: &mut TestAppContext) {
    let (studio, cx) = bound(app);
    adding(&studio, cx, ("http.request", 2));
    into_text(&studio, cx, 0);
    cx.simulate_keystrokes("ctrl-a backspace");
    // The order sample supplies Text variables, so Path is a separate
    // binding that can take one of them instead of a literal.
    assert!(!form(&studio, cx, |form, _| form.one_address()));
    cx.simulate_input("api.example.com");
    let path = form(&studio, cx, |form, _| {
        form.rows
            .iter()
            .position(|r| r.field.key == "path")
            .unwrap()
    });
    into_text(&studio, cx, path);
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("/orders");
    frame(cx);
    let add = cx.debug_bounds("commit-insert").unwrap();
    cx.simulate_click(add.center(), gpui::Modifiers::default());
    frame(cx);
    studio.read_with(cx, |s, _| {
        let error = s.picker.as_ref().and_then(|picker| picker.error);
        assert_eq!(error, None);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let Some(Node::Action { action, .. }) = draft.selected_node() else {
            panic!("the new step is chosen");
        };
        assert_eq!((action.id(), action.version()), ("http.request", 2));
    });
}

/// What a field says that nothing can fill leads somewhere: the step it offers
/// makes a value it takes, and no step is offered where none would do.
#[gpui::test]
fn what_a_field_needs_first_can_fill_it(app: &mut TestAppContext) {
    let (studio, cx) = bound(app);
    let empty = steps::workflow(vec![]);
    let makers = [
        ("table", "csv.read"),
        ("record", "file.info"),
        ("list", "text.split"),
        ("browser", "browser.launch"),
        ("workbook", "excel.create"),
    ];
    let made = makers
        .iter()
        .fold(empty.to_bytes().unwrap(), |draft, (step, id)| {
            let draft = steps::add(&steps::open(&draft), id, 1, step);
            draft.unwrap_or_else(|| panic!("{id}")).to_bytes().unwrap()
        });
    let empty = empty.to_bytes().unwrap();
    let waiting = |cx: &mut VisualTestContext, flow: &[u8], entry: &'static Entry| {
        studio.update_in(cx, |s, w, c| {
            s.home = None;
            s.cancel_picker(w, c);
            let mut draft = Draft::new(steps::open(flow));
            draft.selected = draft.document().body().last().map(|step| step.id().clone());
            s.replace_document(Document::Editable(Box::new(draft)), "Steps", w, c);
            w.activate_window();
            let target = s.document.editable().unwrap().target_after_selection();
            s.stage_entry(entry, target, w, c);
        });
        frame(cx);
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref()?.phase else {
                return None;
            };
            let rows = form.rows.iter().enumerate();
            let rows = rows.filter(|(_, row)| row.waits_for_a_value());
            Some(rows.map(|(at, row)| (at, row.field)).collect::<Vec<_>>())
        })
    };
    let trim = crate::catalog::registered_entry("text.trim", 1).unwrap();
    assert!(waiting(cx, &empty, trim).unwrap().is_empty());
    let listed = studio.update(cx, |s, c| {
        s.library_show_all = true;
        s.library_results(c)
    });
    let (mut refused, mut seen) = (Vec::new(), 0);
    for entry in listed.into_iter().filter(|entry| entry.uses_binding_form()) {
        let Some(before) = waiting(cx, &empty, entry) else {
            // The search keeps the keyboard and says what is needed.
            let table = studio.read_with(cx, |s, _| {
                s.picker
                    .as_ref()
                    .is_some_and(|picker| picker.table_form.is_some())
            });
            if !table {
                refused.push((entry.id, entry.version));
            }
            continue;
        };
        let offers: Vec<_> = { before.iter() }
            .map(|(at, _)| {
                let button: &'static str = format!("add-first-{at}").leak();
                cx.debug_bounds(button).is_some()
            })
            .collect();
        let after = waiting(cx, &made, entry).unwrap();
        for ((at, field), offers) in before.into_iter().zip(offers) {
            let name = format!("{} version {}: {}", entry.id, entry.version, field.key);
            let filled = !after.iter().any(|(still, _)| *still == at);
            assert_eq!(filled, needed_first::takes_a_result(&field.ty), "{name}");
            assert!(filled || !offers, "{name} offers a step that leads nowhere");
            seen += 1;
        }
    }
    assert_eq!(refused, [("excel.read_range", 1), ("excel.close", 1)]);
    assert!(seen > 10, "{seen}");
}

#[gpui::test]
fn save_as_pointer_escape_and_new_name_keep_the_visible_destination(app: &mut TestAppContext) {
    let (studio, cx) = bound(app);
    for locale in [Locale::En, Locale::Vi] {
        studio.update(cx, |s, _| s.locale = locale);
        adding(&studio, cx, ("text.trim", 1));
        into_text(&studio, cx, 0);
        cx.simulate_input("  Order  ");
        frame(cx);
        let press = |cx: &mut VisualTestContext, id: &'static str| {
            let button = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
            cx.simulate_click(button.center(), Default::default());
            frame(cx);
        };
        press(cx, "r4-switch-result-destination");
        cx.simulate_keystrokes("escape");
        frame(cx);
        assert!(form(&studio, cx, |f, _| !f.list_open()
            && f.rows.last().unwrap().active_local().is_some()));
        press(cx, "r4-switch-result-destination");
        press(cx, "dropdown-menu");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        frame(cx);
        assert!(form(&studio, cx, |f, _| f
            .rows
            .last()
            .unwrap()
            .selected()
            .is_some()));
        press(cx, "r4-switch-result-destination");
        let name = form(&studio, cx, |f, c| {
            f.rows
                .last()
                .unwrap()
                .active_local()
                .unwrap()
                .name
                .focus_handle(c)
        });
        cx.update(|w, c| w.focus(&name, c));
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Trimmed order");
        cx.simulate_keystrokes("tab");
        frame(cx);
        press(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Some(Node::Action {
                action: Action::Catalog(step),
                ..
            }) = draft.selected_node()
            else {
                panic!("saved step")
            };
            let output = &step.bindings().outputs["text"];
            assert!(
                draft
                    .document()
                    .variables()
                    .iter()
                    .any(|v| &v.id == output && v.name == "Trimmed order")
            );
        });
    }
}
