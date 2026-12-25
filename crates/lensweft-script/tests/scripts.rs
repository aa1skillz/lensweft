//! Real processes: the worker is the small program of this crate.
use lensweft_script::{Cell, Data, Kind, Problem, Report, Runner, Script, Table, MAX_WHOLE};
use std::time::{Duration, Instant};

fn script(code: &str, results: &[(&str, Kind)]) -> Script {
    Script {
        code: code.into(),
        inputs: Vec::new(),
        results: results
            .iter()
            .map(|&(name, kind)| (name.into(), kind))
            .collect(),
        time: Duration::from_secs(20),
    }
}

fn run(script: &Script) -> Report {
    Runner::new(env!("CARGO_BIN_EXE_lensweft-script-worker").into()).run(script, || false)
}

fn one(code: &str, kind: Kind) -> Result<Data, Problem> {
    run(&script(code, &[("x", kind)]))
        .outcome
        .map(|mut all| all.remove(0))
}

fn text(value: &str) -> Cell {
    Cell::Text(value.into())
}

#[test]
fn the_first_monday_of_a_month_is_worked_out_from_a_date() {
    let mut script = script(
        "const day = new Date(input.from);\n\
         while (day.getUTCDay() !== 1) day.setUTCDate(day.getUTCDate() + 1);\n\
         return { x: day };",
        &[("x", Kind::Date)],
    );
    script.inputs = vec![("from".into(), Data::Date("2027-08-01".into()))];
    assert_eq!(
        run(&script).outcome,
        Ok(vec![Data::Date("2027-08-02".into())])
    );
}

#[test]
fn a_table_goes_in_as_rows_and_comes_back_with_its_columns_in_order() {
    let mut script = script(
        "return { x: input.orders.filter(o => o.Amount > 5).map(o => ({ ...o, Half: o.Amount / 4, Note: null })) };",
        &[("x", Kind::Table)],
    );
    let orders = Table {
        columns: vec![
            "Order".into(),
            "Amount".into(),
            "__proto__".into(),
            "Paid".into(),
        ],
        rows: vec![
            vec![text("DH-1"), Cell::Whole(3), text("a"), Cell::YesNo(true)],
            vec![
                text("Đỗ \"2\"\n"),
                Cell::Whole(10),
                text("b"),
                Cell::YesNo(false),
            ],
        ],
    };
    script.inputs = vec![("orders".into(), Data::Table(orders))];
    let expected = Table {
        columns: ["Order", "Amount", "__proto__", "Paid", "Half", "Note"]
            .map(String::from)
            .into(),
        rows: vec![vec![
            text("Đỗ \"2\"\n"),
            Cell::Whole(10),
            text("b"),
            Cell::YesNo(false),
            text("2.5"),
            text(""),
        ]],
    };
    assert_eq!(run(&script).outcome, Ok(vec![Data::Table(expected)]));
}

#[test]
fn every_kind_goes_in_and_comes_back_the_same() {
    let all = [
        ("t", Kind::Text, Data::Text("Đơn 🙂 \u{2028}".into())),
        ("n", Kind::Whole, Data::Whole(-MAX_WHOLE)),
        ("b", Kind::YesNo, Data::YesNo(false)),
        ("d", Kind::Date, Data::Date("2026-01-01".into())),
        ("l", Kind::List, Data::List(vec!["a".into(), String::new()])),
        (
            "j",
            Kind::Json,
            Data::Json(r#"{"z":1,"a":[null,"x"]}"#.into()),
        ),
    ];
    let mut script = script("return await Promise.resolve({ ...input });", &[]);
    script.results = all
        .iter()
        .map(|(name, kind, _)| ((*name).into(), *kind))
        .collect();
    script.inputs = all
        .iter()
        .map(|(name, _, data)| ((*name).into(), data.clone()))
        .collect();
    let same = all.map(|(_, _, data)| data);
    assert_eq!(run(&script).outcome, Ok(same.into()));
}

#[test]
fn a_result_that_is_not_what_was_declared_is_refused_by_name() {
    let wrong = || Err(Problem::WrongKind("x".into()));
    assert_eq!(one("return { x: '1' }", Kind::Whole), wrong());
    assert_eq!(one("return { x: 1.5 }", Kind::Whole), wrong());
    assert_eq!(one("return { x: NaN }", Kind::Whole), wrong());
    assert_eq!(one("return { x: 1 }", Kind::Text), wrong());
    assert_eq!(one("return { x: 'today' }", Kind::Date), wrong());
    assert_eq!(one("return { x: new Date(5) }", Kind::Date), wrong());
    assert_eq!(one("return { x: [1] }", Kind::List), wrong());
    assert_eq!(one("return { x: {} }", Kind::Table), wrong());
    let inexact = Err(Problem::InexactNumber("x".into()));
    assert_eq!(one("return { x: 2 ** 53 }", Kind::Whole), inexact);
    assert_eq!(
        one("return {}", Kind::Text),
        Err(Problem::MissingResult("x".into()))
    );
    assert_eq!(one("return 5", Kind::Text), Err(Problem::NoResults));
    assert_eq!(one("", Kind::Text), Err(Problem::NoResults));
    let extra = one("return { x: '', y: 1 }", Kind::Text);
    let unknown = |kind| {
        let name = "y".into();
        Err(Problem::UnknownResult { name, kind })
    };
    assert_eq!(extra, unknown(Some(Kind::Whole)));
    for (value, kind) in [
        ("'a'", Some(Kind::Text)),
        ("1.5", Some(Kind::Text)),
        ("true", Some(Kind::YesNo)),
        ("new Date(2027, 7, 2)", Some(Kind::Date)),
        ("['a']", Some(Kind::List)),
        ("[{ a: 1 }]", Some(Kind::Table)),
        ("[]", Some(Kind::Table)),
        ("[1]", Some(Kind::Json)),
        ("{ a: 1 }", Some(Kind::Json)),
        ("null", None),
        ("() => 1", None),
    ] {
        let code = format!("return {{ x: '', y: {value} }}");
        assert_eq!(one(&code, Kind::Text), unknown(kind), "{value}");
    }
    let cell = one("return { x: [{ a: 1 }, { a: {} }] }", Kind::Table);
    let place = Problem::WrongCell {
        result: "x".into(),
        row: 2,
        column: "a".into(),
    };
    assert_eq!(cell, Err(place));
    assert_eq!(run(&script("", &[])).outcome, Ok(Vec::new()));
}

#[test]
fn an_error_names_the_line_of_the_persons_own_code() {
    let threw = one("const a = 1;\n\nnull.b;", Kind::Text);
    let Err(Problem::Threw {
        message,
        line: Some(3),
    }) = &threw
    else {
        panic!("{threw:?}");
    };
    assert!(message.starts_with("TypeError: "), "{message}");
    let syntax = one("let a = 1;\nlet b = = 2;", Kind::Text);
    assert!(
        matches!(syntax, Err(Problem::Syntax { line: Some(2), .. })),
        "{syntax:?}"
    );
    let own = one("throw 'no order'", Kind::Text);
    assert!(
        matches!(&own, Err(Problem::Threw { message, .. }) if message == "no order"),
        "{own:?}"
    );
    assert_eq!(
        one("await new Promise(() => {})", Kind::Text),
        Err(Problem::NeverEnds)
    );
}

#[test]
fn a_script_reaches_nothing_outside_of_it() {
    for name in [
        "require",
        "process",
        "fetch",
        "XMLHttpRequest",
        "WebAssembly",
        "Worker",
        "Deno",
        "std",
        "os",
        "setTimeout",
    ] {
        let code = format!("return {{ x: typeof {name} }}");
        assert_eq!(
            one(&code, Kind::Text),
            Ok(Data::Text("undefined".into())),
            "{name}"
        );
    }
    for module in ["fs", "std", "os", "./a.js", "file:///etc/passwd"] {
        let loaded = one(
            &format!("await import('{module}'); return {{ x: '' }}"),
            Kind::Text,
        );
        assert!(
            matches!(loaded, Err(Problem::Threw { .. })),
            "{module}: {loaded:?}"
        );
    }
}

#[test]
fn what_it_logs_is_kept_also_when_it_fails_and_has_a_limit() {
    let report = run(&script(
        "console.log('rows', 3, { a: [1] }); throw new Error('end')",
        &[],
    ));
    assert_eq!(report.logs, ["rows 3 {\"a\":[1]}"]);
    assert!(!report.logs_cut);
    assert!(matches!(report.outcome, Err(Problem::Threw { .. })));
    let many = run(&script("for (let i = 0; i < 1e4; i++) console.log(i)", &[]));
    assert_eq!(
        (many.logs.len(), many.logs_cut),
        (lensweft_script::MAX_LOGS, true)
    );
    let long = run(&script("console.log('é'.repeat(1e6))", &[]));
    assert_eq!(long.logs[0].chars().count(), lensweft_script::MAX_LOG_CHARS);
    assert!(long.logs_cut);
}

#[test]
fn the_time_limit_ends_loops_and_what_the_engine_cannot_interrupt() {
    for code in [
        "for (;;) {}",
        "for (;;) { try { for (;;) {} } catch {} }",
        "/^(a+)+$/.test('a'.repeat(40) + 'b')",
        "const again = () => Promise.resolve().then(again); await again()",
        // Not one of its checks comes in this: only the end of the process helps.
        "'a'.repeat(5e6).indexOf('a'.repeat(2.5e6) + 'b')",
    ] {
        let mut script = script(code, &[]);
        script.time = Duration::from_millis(300);
        let begin = Instant::now();
        assert_eq!(run(&script).outcome, Err(Problem::TimeLimit), "{code}");
        assert!(begin.elapsed() < Duration::from_secs(5), "{code}");
    }
}

#[test]
fn stop_ends_it_at_once() {
    let script = script("'a'.repeat(5e6).indexOf('a'.repeat(2.5e6) + 'b')", &[]);
    let begin = Instant::now();
    let stop = || begin.elapsed() > Duration::from_millis(200);
    let runner = Runner::new(env!("CARGO_BIN_EXE_lensweft-script-worker").into());
    assert_eq!(runner.run(&script, stop).outcome, Err(Problem::Stopped));
    assert!(begin.elapsed() < Duration::from_secs(5));
}

#[test]
fn too_much_memory_or_depth_ends_the_script_only() {
    let memory = "const all = []; for (;;) all.push('x'.repeat(1e6) + all.length)";
    assert_eq!(run(&script(memory, &[])).outcome, Err(Problem::MemoryLimit));
    let deep = run(&script("const f = () => f() + 1; f()", &[])).outcome;
    assert!(matches!(deep, Err(Problem::Threw { .. })), "{deep:?}");
}

#[test]
fn too_much_data_and_numbers_that_would_change_are_refused() {
    let big = "const row = { a: 'x'.repeat(1e6) }; return { x: Array(100).fill(row) }";
    assert_eq!(one(big, Kind::Table), Err(Problem::TooMuchData));
    let mut script = script("", &[]);
    script.inputs = vec![("id".into(), Data::Whole(MAX_WHOLE + 1))];
    assert_eq!(
        run(&script).outcome,
        Err(Problem::InexactNumber("id".into()))
    );
}

#[test]
fn a_program_that_is_missing_or_no_worker_is_told() {
    let script = script("", &[]);
    let missing = Runner::new("no-such-program".into()).run(&script, || false);
    assert_eq!(missing.outcome, Err(Problem::CannotStart));
}

/// The app can end at any time; its worker must not stay.
#[test]
fn a_worker_ends_itself_when_its_input_closes() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut script = script("'a'.repeat(5e6).indexOf('a'.repeat(2.5e6) + 'b')", &[]);
    script.time = Duration::from_secs(200);
    let mut worker = Command::new(env!("CARGO_BIN_EXE_lensweft-script-worker"))
        .arg("--lensweft-script-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    writeln!(input, "{}", serde_json::to_string(&script).unwrap()).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(worker.try_wait().unwrap().is_none());
    drop(input);
    let begin = Instant::now();
    while worker.try_wait().unwrap().is_none() {
        if begin.elapsed() > Duration::from_secs(5) {
            let _ = worker.kill();
            panic!("the worker stayed");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn half_of_a_character_is_named_and_does_not_stop_the_console() {
    let half = "const half = '\u{1f642}'.slice(0, 1); console.log(half, [half]);";
    let report = run(&script(
        &format!("{half} return {{ x: 'a' }}"),
        &[("x", Kind::Text)],
    ));
    assert!(report.outcome.is_ok(), "{:?}", report.outcome);
    assert_eq!(report.logs.len(), 1);
    for code in [
        "return { x: half }",
        "return { x: [{ a: half }] }",
        "return { x: [{ [half]: 1 }] }",
    ] {
        let kind = if code.contains('[') {
            Kind::Table
        } else {
            Kind::Text
        };
        let found = one(&format!("{half} {code}"), kind);
        assert_eq!(found, Err(Problem::HalfCharacter), "{code}");
    }
}

/// The copies that this side makes are outside the memory limit of the script.
#[test]
fn one_long_text_in_many_places_is_stopped_early() {
    let long = "const long = 'x'.repeat(4e6);";
    let logs = format!("{long} console.log(...Array(5000).fill(long))");
    let report = run(&script(&logs, &[]));
    assert!(report.outcome.is_ok() && report.logs_cut);
    let row = "const row = {}; for (let i = 0; i < 5000; i++) row['c' + i] = long;";
    let table = one(&format!("{long} {row} return {{ x: [row] }}"), Kind::Table);
    assert_eq!(table, Err(Problem::TooMuchData));
}
