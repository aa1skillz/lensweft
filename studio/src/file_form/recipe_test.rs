//! Every action with a recipe, from the picker into the workflow. A new recipe
//! that Studio offers is tried here without a new test.
use super::tests::full_form;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{
    Date,
    recipe::{self, Argument, Given, Recipe},
    workflow::{OpenedWorkflow, decode},
};
use lensweft_runtime::runtime_v1::{Terminal, Value};
use serde_json::{Value as Json, json};

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.run_until_parked();
    (studio, cx)
}

/// An empty workflow, with one variable for the result or with none.
fn open(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    recipe: &Recipe,
    locale: Locale,
    declared: bool,
) {
    let ty = match recipe.output().unwrap().1 {
        Scalar::Text => "Text",
        Scalar::Integer => "Integer",
        Scalar::Boolean => "Boolean",
        Scalar::Date => "Date",
        _ => panic!("no type of a recipe"),
    };
    let mut wire = json!({
        "schema_version":1,"workflow_id":"recipes","name":"Recipes","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
        "variables":[{"id":"answer","name":"Answer","type":ty,"scope":"output"}]
    });
    if !declared {
        wire["variables"] = json!([]);
    }
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic workflow")
    };
    studio.update_in(cx, |s, w, app| {
        s.locale = locale;
        let document = Document::Editable(Box::new(Draft::new(workflow)));
        s.replace_document(document, "Recipes", w, app);
        w.activate_window();
        w.focus(&s.search_trigger, app);
    });
    cx.run_until_parked();
}

fn form(studio: &Studio) -> &BindingForm {
    let Phase::Bindings(form) = &studio.picker.as_ref().expect("a picker").phase else {
        panic!("a form with fields")
    };
    form
}

/// Go through the picker, fill every field and put the step in.
fn insert(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    recipe: &Recipe,
    declared: bool,
) -> Json {
    let name = format!("{}@{}", recipe.id, recipe.version);
    let sample = recipe.samples.iter().find(|one| one.gives.is_ok()).unwrap();
    cx.simulate_keystrokes("a");
    cx.simulate_input(&name);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    full_form(cx);
    let rows = studio.read_with(cx, |s, _| {
        let form = form(s);
        assert_eq!(
            (form.entry.id, form.entry.version),
            (recipe.id, recipe.version)
        );
        form.rows.len()
    });
    assert_eq!(rows, sample.inputs.len() + 1, "{name}");
    for (at, value) in sample.inputs.iter().enumerate() {
        let chosen = studio.update_in(cx, |s, w, app| {
            let form = form(s);
            let row = &form.rows[at];
            let Some(input) = row.literal() else {
                w.focus(&row.focus, app);
                form.reveal_focus(w, app);
                app.notify();
                let Argument::Text(value) = value else {
                    panic!("only a text is chosen from a list")
                };
                return Some(row.options.iter().position(|one| one == value).unwrap());
            };
            w.focus(&input.focus_handle(app), app);
            form.reveal_focus(w, app);
            app.notify();
            None
        });
        cx.run_until_parked();
        // A list starts with nothing chosen, and each press takes the next.
        if let Some(chosen) = chosen {
            for _ in 0..=chosen {
                cx.simulate_keystrokes("space");
            }
            cx.run_until_parked();
            continue;
        }
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(&match value {
            Argument::Text(text) => (*text).to_owned(),
            Argument::Integer(number) => number.to_string(),
            Argument::Boolean(value) => value.to_string(),
            Argument::Date(date) => date.to_string(),
        });
        cx.run_until_parked();
    }
    // The result is a value of its own with a ready name.
    studio.update_in(cx, |s, w, app| {
        let form = form(s);
        let own = form.rows[rows - 1].active_local().expect("a new value");
        assert!(!own.name.read(app).value().is_empty());
        w.focus(&own.name.focus_handle(app), app);
        form.reveal_focus(w, app);
        app.notify();
    });
    cx.run_until_parked();
    if declared {
        // The value that is there is one press away.
        cx.simulate_keystrokes("tab space");
    } else {
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Answer");
    }
    cx.run_until_parked();
    let commit = cx.debug_bounds("commit-insert").expect("the insert button");
    cx.simulate_click(commit.center(), Default::default());
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let error = s.picker.as_ref().and_then(|picker| picker.error);
        assert_eq!(error, None, "{name}");
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1, "{name}");
        serde_json::from_slice(&draft.workflow_bytes()).unwrap()
    })
}

#[gpui::test]
fn every_offered_recipe_goes_from_the_picker_into_the_workflow(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut offered: Vec<_> = recipe::all().collect();
    // A text put together has a form of its own, with its own tests.
    offered.retain(|one| {
        let entry = crate::catalog::registered_entry(one.id, one.version);
        entry.is_some_and(|entry| !entry.has_own_form())
    });
    assert!(offered.len() > 5);
    let both = [true, false];
    let cases = offered.into_iter().enumerate();
    for ((at, recipe), declared) in cases.flat_map(|case| both.map(|declared| (case, declared))) {
        let locale = [Locale::En, Locale::Vi][at % 2];
        open(&studio, cx, recipe, locale, declared);
        let wire = insert(&studio, cx, recipe, declared);
        let step = &wire["body"][0];
        assert_eq!(step["action"], recipe.id);
        assert_eq!(step["version"], recipe.version);
        let variables = wire["variables"].as_array().unwrap();
        assert_eq!(variables.len(), 1, "{}", recipe.id);
        assert_eq!(variables[0]["name"], "Answer");
        let scope = if declared { "output" } else { "local" };
        assert_eq!(variables[0]["scope"], scope);
        let result = &step["outputs"][recipe.output().unwrap().0];
        assert_eq!(result, &variables[0]["id"]);
        let sample = recipe.samples.iter().find(|one| one.gives.is_ok()).unwrap();
        for (field, value) in recipe.inputs().zip(sample.inputs) {
            let input = field.key;
            let saved = &step["inputs"][input]["value"]["value"];
            let given = match value {
                Argument::Text(text) => json!(text),
                Argument::Integer(number) => json!(number),
                Argument::Boolean(value) => json!(value),
                Argument::Date(date) => json!(date.to_string()),
            };
            assert_eq!(*saved, given, "{} {input}", recipe.id);
        }
    }
}

/// The run gets the day from the computer, not from the workflow.
#[gpui::test]
fn todays_date_is_the_day_of_the_run(cx: &mut TestAppContext) {
    let recipe = recipe::find(
        lensweft_catalog::DATE_NOW_ID,
        lensweft_catalog::DATE_TODAY_VERSION,
    )
    .unwrap();
    assert!(matches!(recipe.samples[0].gives, Ok(Given::Date(..))));
    let (studio, cx) = setup(cx);
    open(&studio, cx, recipe, Locale::En, true);
    insert(&studio, cx, recipe, true);
    // The test can run over midnight.
    let before = crate::today::today().expect("a time zone");
    cx.simulate_keystrokes("ctrl-f5");
    cx.run_until_parked();
    for _ in 0..500 {
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
    }
    let given: Option<Date> = studio.read_with(cx, |s, _| {
        let report = s.last_report()?;
        assert_eq!(report.terminal, Terminal::Succeeded);
        match report.outputs.as_slice() {
            [(_, Value::Date(date))] => Some(*date),
            _ => None,
        }
    });
    let after = crate::today::today().unwrap();
    assert!(given == Some(before) || given == Some(after), "{given:?}");
}
