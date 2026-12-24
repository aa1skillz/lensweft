//! Every recipe in a whole run of a saved workflow: with typed values and with
//! values from variables. A new recipe is tried here without a new test.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::{
    recipe::{all, Answer, Argument, Needs, Problem, Recipe},
    workflow::{column_identity::saved::decode_for_run, OpenedWorkflow},
    Date, Id, Scalar,
};
use lensweft_runtime::runtime_v1::*;
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{collections::HashMap, time::Duration};
use tables::{id, literal, run_key, step, wire};

fn today() -> Option<Date> {
    Date::new(2026, 12, 24)
}

fn name(ty: Scalar) -> &'static str {
    match ty {
        Scalar::Text => "Text",
        Scalar::Integer => "Integer",
        Scalar::Boolean => "Boolean",
        Scalar::Date => "Date",
        _ => panic!("no type of a recipe"),
    }
}

fn given(value: Argument<'_>) -> (Json, Value) {
    match value {
        Argument::Text(text) => (json!(text), Value::Text(text.to_owned())),
        Argument::Integer(number) => (json!(number), Value::Integer(number)),
        Argument::Boolean(value) => (json!(value), Value::Boolean(value)),
        Argument::Date(date) => (json!(date.to_string()), Value::Date(date)),
    }
}

/// A value of a run does not print itself.
fn shown(value: &Value) -> Answer {
    match value {
        Value::Text(text) => Answer::Text(text.clone()),
        Value::Integer(number) => Answer::Integer(*number),
        Value::Boolean(value) => Answer::Boolean(*value),
        Value::Date(date) => Answer::Date(*date),
        _ => panic!("no answer of a recipe"),
    }
}

/// One step. `variables` says whether its inputs come from the host.
fn file(
    recipe: &Recipe,
    values: &[Argument<'_>],
    variables: bool,
) -> (Vec<u8>, HashMap<Id, Value>) {
    let mut inputs = json!({});
    let mut host = HashMap::new();
    let (output, ty) = recipe.output().unwrap();
    let mut declared = vec![("answer".to_owned(), name(ty), "output")];
    for (field, one) in recipe.inputs().zip(values) {
        let input = field.key;
        let (typed, held) = given(*one);
        let ty = recipe.input_type(input);
        if recipe.composed().any(|key| key == input) {
            let mut piece = json!({"kind": "typed", "text": typed});
            if variables {
                let variable = format!("in_{input}");
                declared.push((variable.clone(), "Text", "input"));
                host.insert(id(&variable), held);
                piece = json!({"kind": "text", "id": variable});
            }
            inputs[input] = literal("JSON", json!({"pieces": [piece]}));
            continue;
        }
        inputs[input] = match ty {
            Some(ty) if variables => {
                let variable = format!("in_{input}");
                declared.push((variable.clone(), name(ty), "input"));
                host.insert(id(&variable), held);
                json!({"kind": "variable", "id": variable})
            }
            _ => literal(name(ty.unwrap_or(Scalar::Text)), typed),
        };
    }
    let mut outputs = json!({});
    outputs[output] = json!("answer");
    let mut node = step("work", recipe.id, inputs, outputs);
    node["version"] = json!(recipe.version);
    let declared: Vec<_> = declared
        .iter()
        .map(|(id, ty, scope)| (id.as_str(), *ty, *scope))
        .collect();
    (wire(&declared, vec![node]), host)
}

fn run_on(wire: &[u8], inputs: &HashMap<Id, Value>, today: Option<Date>) -> RunReport {
    let run = run_key(wire);
    run_with(
        Request {
            workflow: wire,
            workflow_id: &run.workflow_id,
            revision: run.revision,
            revision_hash: run.revision_hash,
            generation: run.generation,
            inputs,
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
        },
        Host {
            today,
            ..Host::default()
        },
        &|_| {},
    )
}

fn body(file: &[u8]) -> Json {
    serde_json::from_slice::<Json>(file).unwrap()["body"].clone()
}

#[test]
fn every_recipe_runs_its_samples() {
    for recipe in all() {
        assert!(is_supported(recipe.id, recipe.version));
        for (at, sample) in recipe.samples.iter().enumerate() {
            for variables in [false, true] {
                let case = format!("{} sample {at}, variables: {variables}", recipe.id);
                let (wire, inputs) = file(recipe, sample.inputs, variables);
                let report = run_on(&wire, &inputs, today());
                match sample.gives {
                    Ok(answer) => {
                        assert_eq!(report.terminal, Terminal::Succeeded, "{case}");
                        let [(to, given)] = &report.outputs[..] else {
                            panic!("{case}: one result")
                        };
                        assert_eq!((to, shown(given)), (&id("answer"), answer.into()), "{case}");
                        let Ok(OpenedWorkflow::Editable(open)) = decode_for_run(&wire) else {
                            panic!("{case} opens")
                        };
                        assert_eq!(body(&open.to_bytes().unwrap()), body(&wire), "{case}");
                    }
                    // A step that can never work is not opened at all. With
                    // variables it is known only when their values are there.
                    Err(problem) => {
                        assert!(report.outputs.is_empty(), "{case}");
                        let failed = match problem {
                            Problem::Limit => Failure::Limit,
                            Problem::Invalid => Failure::InvalidBinding,
                        };
                        if inputs.len() == sample.inputs.len() {
                            assert_eq!(report.terminal, Terminal::Failed(failed), "{case}");
                        } else {
                            assert_ne!(report.terminal, Terminal::Succeeded, "{case}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_variable_of_another_type_is_refused() {
    for recipe in all() {
        let sample = recipe.samples.iter().find(|one| one.gives.is_ok()).unwrap();
        let (_, variables) = file(recipe, sample.inputs, true);
        for variable in variables.keys() {
            let (bytes, mut inputs) = file(recipe, sample.inputs, true);
            let mut changed: Json = serde_json::from_slice(&bytes).unwrap();
            let mut declared = changed["variables"].as_array_mut().unwrap().iter_mut();
            let one = declared.find(|one| one["id"] == variable.as_str()).unwrap();
            let (ty, held) = match one["type"] == "Boolean" {
                true => ("Text", Value::Text("x".into())),
                false => ("Boolean", Value::Boolean(true)),
            };
            one["type"] = json!(ty);
            inputs.insert(variable.clone(), held);
            let report = run_on(&serde_json::to_vec(&changed).unwrap(), &inputs, today());
            let rejected = matches!(report.terminal, Terminal::Rejected(_));
            assert!(
                rejected,
                "{} {variable:?}: {:?}",
                recipe.id, report.terminal
            );
        }
    }
}

#[test]
fn a_step_that_needs_today_is_refused_without_it() {
    let needs = |recipe: &Recipe| recipe.needs == Needs::Today;
    assert!(all().any(needs));
    for recipe in all() {
        let sample = recipe.samples.iter().find(|one| one.gives.is_ok()).unwrap();
        let (wire, inputs) = file(recipe, sample.inputs, true);
        let ended = match needs(recipe) {
            true => Terminal::Rejected(Failure::NoDate),
            false => Terminal::Succeeded,
        };
        assert_eq!(
            run_on(&wire, &inputs, None).terminal,
            ended,
            "{}",
            recipe.id
        );
        assert_eq!(needs_host(recipe.id, recipe.version), needs(recipe));
    }
}

/// Step `made` gives a text and `work` puts it together with the inputs.
fn letter(pieces: Json) -> Vec<u8> {
    let made = step(
        "made",
        "text.trim",
        json!({"text": {"kind": "variable", "id": "name"}}),
        json!({"text": "short"}),
    );
    let setting = literal("JSON", json!({ "pieces": pieces }));
    let mut work = step(
        "work",
        "text.format",
        json!({ "pieces": setting }),
        json!({"text": "answer"}),
    );
    work["version"] = json!(2);
    let declared = [
        ("name", "Text", "input"),
        ("count", "Integer", "input"),
        ("day", "Date", "input"),
        ("short", "Text", "local"),
        ("answer", "Text", "output"),
    ];
    wire(&declared, vec![made, work])
}

fn letter_inputs(name: &str) -> HashMap<Id, Value> {
    [
        (id("name"), Value::Text(name.to_owned())),
        (id("count"), Value::Integer(-1200)),
        (id("day"), Value::Date(Date::new(2026, 2, 3).unwrap())),
    ]
    .into()
}

#[test]
fn a_text_is_put_together_from_typed_text_and_variables() {
    let day = |style: &str| json!({"kind": "date", "id": "day", "style": style});
    let typed = |text: &str| json!({"kind": "typed", "text": text});
    let wire = letter(json!([
        typed("Chào {name} "),
        {"kind": "text", "id": "short"},
        typed(": "),
        {"kind": "number", "id": "count"},
        typed("\n"),
        day("day_first"),
        typed(" "),
        day("month_first"),
        typed(" "),
        day("year_first"),
    ]));
    let report = run_on(&wire, &letter_inputs("  Hà "), None);
    assert_eq!(report.terminal, Terminal::Succeeded);
    let [(_, given)] = &report.outputs[..] else {
        panic!("one result")
    };
    let text = "Chào {name} Hà: -1200\n03/02/2026 02/03/2026 2026-02-03";
    assert_eq!(shown(given), Answer::Text(text.to_owned()));
}

#[test]
fn a_text_that_gets_too_long_fails_its_step() {
    let short = json!({"kind": "text", "id": "short"});
    let used = json!({"kind": "number", "id": "count"});
    let day = json!({"kind": "date", "id": "day", "style": "year_first"});
    let wire = letter(json!([short, short, used, day]));
    for (length, ended) in [
        (4000, Terminal::Succeeded),
        (4094, Terminal::Failed(Failure::Limit)),
    ] {
        let report = run_on(&wire, &letter_inputs(&"a".repeat(length)), None);
        assert_eq!(report.terminal, ended, "{length}");
    }
}

#[test]
fn a_piece_that_does_not_fit_is_not_run() {
    let rest = [
        json!({"kind": "text", "id": "short"}),
        json!({"kind": "number", "id": "count"}),
        json!({"kind": "date", "id": "day", "style": "day_first"}),
    ];
    let with = |piece: Json| {
        let mut pieces = rest.to_vec();
        pieces.push(piece);
        run_on(&letter(json!(pieces)), &letter_inputs("a"), None).terminal
    };
    assert_eq!(
        with(json!({"kind": "typed", "text": "."})),
        Terminal::Succeeded
    );
    for piece in [
        json!({"kind": "typed", "text": ""}),
        json!({"kind": "typed", "text": "a", "id": "short"}),
        json!({"kind": "text", "id": "count"}),
        json!({"kind": "text", "id": "answer"}),
        json!({"kind": "text", "id": "nobody"}),
        json!({"kind": "number", "id": "short"}),
        json!({"kind": "date", "id": "day"}),
        json!({"kind": "date", "id": "day", "style": "long"}),
        json!({"kind": "expression", "text": "1 + 1"}),
    ] {
        let ended = with(piece.clone());
        assert!(matches!(ended, Terminal::Rejected(_)), "{piece}: {ended:?}");
    }
}
