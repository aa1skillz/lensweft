//! Formulas with their results, which are those of Excel for the same values.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::{
    formula::Formula, workflow::column_identity::saved::decode_for_run, workflow::OpenedWorkflow,
    Date, Id, Scalar,
};
use lensweft_runtime::runtime_v1::*;
use lensweft_wait::{Deadline, StopSignal, WaitError};
use serde_json::json;
use std::{collections::HashMap, time::Duration};

fn values() -> HashMap<Id, Value> {
    let day = Date::new(2026, 12, 31).unwrap();
    [
        ("Customer", Value::Text("Nguyễn Văn An".into())),
        ("Amount", Value::Integer(1_250_000)),
        ("Due", Value::Date(day)),
        ("Paid", Value::Boolean(false)),
        ("Zero", Value::Integer(0)),
    ]
    .into_iter()
    .map(|(name, value)| (Id::new(name).unwrap(), value))
    .collect()
}

fn read(text: &str) -> Formula {
    let lookup = |name: &str| {
        let ty = match name {
            "Customer" | "Gone" => Scalar::Text,
            "Amount" | "Zero" => Scalar::Integer,
            "Due" => Scalar::Date,
            "Paid" => Scalar::Boolean,
            _ => return None,
        };
        Some((Id::new(name).unwrap(), ty))
    };
    Formula::read(text, &lookup).unwrap_or_else(|mistake| panic!("{text}: {mistake:?}"))
}

fn run(text: &str) -> Result<String, Failure> {
    let deadline = Deadline::after(Duration::from_secs(20)).unwrap();
    let today = Date::new(2026, 12, 24);
    let control = StopSignal::default().control();
    let value = evaluate_formula(&read(text), &values(), today, &control, deadline)?;
    Ok(match value {
        Value::Text(text) => text,
        Value::Integer(number) => number.to_string(),
        Value::Boolean(value) => value.to_string().to_uppercase(),
        Value::Date(date) => date.to_string(),
        _ => panic!("no value of a formula"),
    })
}

#[test]
fn a_formula_gives_what_excel_gives() {
    for (text, gives) in [
        ("UPPER([Customer])", "NGUYỄN VĂN AN"),
        ("LOWER(\"ĐƠN 5\")", "đơn 5"),
        ("LEN([Customer])", "13"),
        ("REPT(\"ab\", 3)", "ababab"),
        ("REPT(\"ab\", 0)", ""),
        ("SUBSTITUTE(\"1.250.000\", \".\", \"\")", "1250000"),
        // The signs do not see capital letters, EXACT does.
        ("\"ĐƠN\" = \"đơn\"", "TRUE"),
        ("\"a\" <> \"b\"", "TRUE"),
        ("EXACT(\"A\", \"a\")", "FALSE"),
        ("\"HD-\" & [Amount] & \"\"", "HD-1250000"),
        ("\"\" & \"\"", ""),
        ("[Amount] - 1000000 * 2", "-750000"),
        ("-[Amount] + 1", "-1249999"),
        ("ABS(3 - 10)", "7"),
        ("MIN(4, 2, 9)", "2"),
        ("MAX(4, 2, 9, 5)", "9"),
        ("MAX(4)", "4"),
        ("QUOTIENT(7, 2)", "3"),
        ("QUOTIENT(-7, 2)", "-3"),
        ("TODAY()", "2026-12-24"),
        ("TODAY() + 30", "2027-01-23"),
        ("[Due] - 31", "2026-11-30"),
        ("[Due] - TODAY()", "7"),
        ("DAYS(TODAY(), [Due])", "-7"),
        ("YEAR([Due]) * 100 + MONTH([Due])", "202612"),
        ("DAY(TODAY())", "24"),
        ("TEXT([Due], \"dd/MM/yyyy\")", "31/12/2026"),
        ("TEXT([Due], \"MM/dd/yyyy\")", "12/31/2026"),
        ("TEXT([Due], \"yyyy-MM-dd\")", "2026-12-31"),
        ("[Due] > TODAY()", "TRUE"),
        ("[Due] <= TODAY()", "FALSE"),
        ("[Amount] >= 1250000", "TRUE"),
        ("AND([Amount] > 1, NOT([Paid]))", "TRUE"),
        ("AND([Amount] > 1, [Paid])", "FALSE"),
        ("OR([Paid], 1 = 2)", "FALSE"),
        ("OR([Paid], 1 = 1, 1 = 2)", "TRUE"),
        ("\"[\" & TRIM(\"  a   b c \") & \"]\"", "[a b c]"),
        ("TRIM(\"\")", ""),
        ("LEFT([Customer], 6)", "Nguyễn"),
        ("LEFT(\"abc\")", "a"),
        ("LEFT(\"abc\", 9)", "abc"),
        ("LEFT(\"abc\", 0)", ""),
        ("RIGHT([Customer], 6)", "Văn An"),
        ("RIGHT(\"abc\")", "c"),
        ("RIGHT(\"\")", ""),
        ("RIGHT(\"abc\", 9)", "abc"),
        ("MID([Customer], 8, 3)", "Văn"),
        ("MID(\"abc\", 9, 3)", ""),
        ("MID(\"abc\", 2, 9)", "bc"),
        ("DATE(2026, 12, 25)", "2026-12-25"),
        ("DATE(2026, 14, 1)", "2027-02-01"),
        ("DATE(2027, 0, 31)", "2026-12-31"),
        ("DATE(2027, 3, 0)", "2027-02-28"),
        ("DATE(2028, 3, 0)", "2028-02-29"),
        ("DATE(2026, 2, 31)", "2026-03-03"),
        ("DATE(2026, -1, 1)", "2025-11-01"),
        ("DATE(1900, 1, 59)", "1900-02-28"),
        // 25 December 2026 is a Friday.
        ("WEEKDAY(DATE(2026, 12, 25))", "6"),
        ("WEEKDAY(DATE(2026, 12, 25), 2)", "5"),
        ("WEEKDAY(DATE(2026, 12, 25), 3)", "4"),
        ("WEEKDAY(DATE(2026, 12, 25), 11)", "5"),
        ("WEEKDAY(DATE(2026, 12, 25), 15)", "1"),
        ("WEEKDAY(DATE(2026, 12, 25), 16)", "7"),
        ("WEEKDAY(DATE(2026, 12, 25), 17)", "6"),
        ("WEEKDAY(DATE(2026, 12, 27))", "1"),
        // The first Monday of a month.
        ("DATE(2027, 8, 8) - WEEKDAY(DATE(2027, 8, 6))", "2027-08-02"),
        // Only the way that is taken is worked out.
        ("IF([Zero] = 0, 0, QUOTIENT(5, [Zero]))", "0"),
        (
            "IF([Paid], \"đã trả\", IF([Due] < TODAY(), \"quá hạn\", \"còn hạn\"))",
            "còn hạn",
        ),
    ] {
        assert_eq!(run(text).as_deref(), Ok(gives), "{text}");
    }
}

#[test]
fn a_formula_without_an_answer_says_why() {
    for (text, failure) in [
        ("[Gone]", Failure::MissingValue),
        ("QUOTIENT(5, [Zero])", Failure::ZeroDivisor),
        ("REPT(\"0123456789\", 820)", Failure::Limit),
        ("REPT(\"a\", 8000) & REPT(\"a\", 193)", Failure::Limit),
        ("SUBSTITUTE(\"a\", \"\", \"b\")", Failure::EmptyPattern),
        // The first one decides already, and the second is still looked at.
        ("AND(1 = 2, [Gone] = \"a\")", Failure::MissingValue),
    ] {
        assert_eq!(run(text).as_ref(), Err(&failure), "{text}");
    }
    for text in [
        "9223372036854775807 + 1",
        "[Amount] * 9223372036854775807",
        "-(0 - 9223372036854775807 - 1)",
        "TODAY() + 9999999999",
        "REPT(\"0\", 2 - LEN(\"ABC\"))",
        "LEFT(\"abc\", 1 - 2)",
        "RIGHT(\"abc\", 1 - 2)",
        "MID(\"abc\", 0, 1)",
        "MID(\"abc\", 1, 1 - 2)",
        // Excel makes 1926 of it.
        "DATE(26, 1, 1)",
        "DATE(10000, 1, 1)",
        "DATE(9999, 13, 1)",
        "DATE(2026, 32768, 1)",
        "DATE(2026, 1, 32768)",
        "DATE(2026, 9223372036854775807, 1)",
        "DATE(2026, 1, -9223372036854775807 - 1)",
        // Excel has a day there that never was.
        "DATE(1900, 2, 29)",
        "DATE(1900, 3, 0)",
        "DATE(1900, 1, 0)",
        "WEEKDAY(DATE(1900, 2, 1))",
        "WEEKDAY(TODAY(), 0)",
        "WEEKDAY(TODAY(), 4)",
        "WEEKDAY(TODAY(), 18)",
    ] {
        assert_eq!(run(text), Err(Failure::OutOfRange), "{text}");
    }
    // The text of a file can be longer than a text step takes.
    let mut long = values();
    let name = long
        .keys()
        .find(|id| id.as_str() == "Customer")
        .unwrap()
        .clone();
    long.insert(name, Value::Text("a".repeat(20_000)));
    for text in [
        "[Customer]",
        "IF(TRUE, [Customer], \"\")",
        "LEN([Customer])",
    ] {
        let control = StopSignal::default().control();
        let deadline = Deadline::after(Duration::from_secs(20)).unwrap();
        let result = evaluate_formula(&read(text), &long, None, &control, deadline);
        assert_eq!(result.err(), Some(Failure::Limit), "{text}");
    }

    // A host without a clock, and a stop.
    let deadline = Deadline::after(Duration::from_secs(20)).unwrap();
    let signal = StopSignal::default();
    let control = signal.control();
    let result = evaluate_formula(&read("TODAY()"), &values(), None, &control, deadline);
    assert_eq!(result.err(), Some(Failure::NoDate));
    signal.stop();
    let result = evaluate_formula(&read("LEN(\"a\")"), &values(), None, &control, deadline);
    assert_eq!(result.err(), Some(Failure::Wait(WaitError::Stopped)));
}

/// A step that gives `to` the value of a formula.
fn set(node: &str, text: &str, to: &str) -> serde_json::Value {
    let setting = read(text).setting().unwrap();
    let formula = tables::literal("JSON", setting.as_value().clone());
    let (inputs, outputs) = (json!({"formula": formula}), json!({"value": to}));
    let mut step = tables::step(node, "var.set", inputs, outputs);
    step["version"] = json!(3);
    step
}

fn report(wire: &[u8], today: Option<Date>) -> RunReport {
    let run = tables::run_key(wire);
    let mut inputs = values();
    inputs.retain(|name, _| ["Customer", "Amount"].contains(&name.as_str()));
    run_with(
        Request {
            workflow: wire,
            workflow_id: &run.workflow_id,
            revision: run.revision,
            revision_hash: run.revision_hash,
            generation: run.generation,
            inputs: &inputs,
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

#[test]
fn a_step_gives_a_variable_the_value_of_a_formula() {
    let declared = [
        ("Customer", "Text", "input"),
        ("Amount", "Integer", "input"),
        ("Paid", "Boolean", "local"),
        ("Due", "Date", "output"),
        ("Zero", "Integer", "output"),
        ("Gone", "Text", "output"),
    ];
    // Later formulas read what earlier ones gave.
    let steps = vec![
        set("large", "[Amount] >= 1000000", "Paid"),
        set("due", "TODAY() + 30", "Due"),
        set("tax", "QUOTIENT([Amount], 10)", "Zero"),
        set(
            "note",
            "UPPER([Customer]) & \": \" & IF([Paid], TEXT([Due], \"dd/mm/yyyy\"), \"-\") & \" \" & [Zero]",
            "Gone",
        ),
    ];
    let wire = tables::wire(&declared, steps.clone());
    let done = report(&wire, Date::new(2026, 12, 24));
    assert_eq!(done.terminal, Terminal::Succeeded);
    let note = done
        .outputs
        .iter()
        .find(|(name, _)| name.as_str() == "Gone");
    let Some((_, Value::Text(note))) = note else {
        panic!("a text")
    };
    assert_eq!(note, "NGUYỄN VĂN AN: 23/01/2027 125000");
    // Without a clock the run does not begin.
    let refused = report(&wire, None);
    assert_eq!(refused.terminal, Terminal::Rejected(Failure::NoDate));
    // A failure names its step.
    let wire_with = |text| tables::wire(&declared, vec![set("work", text, "Zero")]);
    for (text, failure) in [
        (
            "QUOTIENT(LEN([Customer]), [Amount] - 1250000)",
            Failure::ZeroDivisor,
        ),
        (
            "LEN([Customer]) * [Amount] * 9223372036854775807",
            Failure::OutOfRange,
        ),
    ] {
        let failed = report(&wire_with(text), None);
        assert_eq!(failed.terminal, Terminal::Failed(failure), "{text}");
        assert_eq!(failed.rejected_node.unwrap().as_str(), "work");
    }
    // The saved workflow reads back as it was.
    let OpenedWorkflow::Editable(draft) = decode_for_run(&wire).unwrap() else {
        panic!("it can be edited")
    };
    assert_eq!(draft.editor().document().body().len(), 4);

    let opens = |steps: Vec<serde_json::Value>| {
        let wire = tables::wire(&declared, steps);
        matches!(decode_for_run(&wire), Ok(OpenedWorkflow::Editable(_)))
    };
    assert!(opens(steps.clone()));
    // Not yet given, given to itself, another type, an input as the target.
    assert!(!opens(steps[3..].to_vec()));
    assert!(!opens(vec![set("own", "[Zero] + 1", "Zero")]));
    assert!(!opens(vec![set("type", "[Amount] + 1", "Gone")]));
    assert!(!opens(vec![set("input", "1 + 1", "Amount")]));
}
