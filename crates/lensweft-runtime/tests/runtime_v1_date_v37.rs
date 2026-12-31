//! V37 actual clock-free authored Date workflow and atomic component outputs.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, Date, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Phase, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn date(s: &str) -> Date {
    Date::from_wire(s).unwrap()
}
fn lit(s: &str) -> Input {
    Input::Date(date(s))
}
fn var(s: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: s.into(),
        ty,
        scope,
    }
}
fn act(
    identity: &str,
    inputs: Vec<(&str, Input)>,
    outputs: Vec<(&str, &str)>,
) -> Result<Action, lensweft_editor::EditError> {
    Action::catalog(
        identity,
        1,
        Bindings {
            inputs: inputs
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
            outputs: outputs
                .into_iter()
                .map(|(key, value)| (key.into(), id(value)))
                .collect(),
        },
    )
}
fn draft() -> WorkflowDraft {
    let mut variables = vec![
        var("source", Scalar::Date, Scope::Input),
        var("text_input", Scalar::Text, Scope::Input),
        var("text_out", Scalar::Text, Scope::Output),
    ];
    variables.extend(
        ["parsed", "first", "added", "unwritten"]
            .into_iter()
            .map(|key| var(key, Scalar::Date, Scope::Local)),
    );
    variables.extend(
        ["year", "month", "day", "weekday", "days", "next"]
            .into_iter()
            .map(|key| var(key, Scalar::Integer, Scope::Output)),
    );
    variables.push(var("compare", Scalar::Boolean, Scope::Output));
    WorkflowDraft::new(
        "Clock-free Dates",
        EditorSession::new(
            WorkflowDocument::with_variables(id("flow"), 1, vec![], variables).unwrap(),
        ),
    )
}
fn slot(d: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    InsertionSlot {
        workflow: d.editor().document().id().clone(),
        revision: d.editor().document().revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}
fn insert(
    d: &mut WorkflowDraft,
    node: &str,
    left: Option<&str>,
    right: Option<&str>,
    action: Action,
) -> Result<(), lensweft_editor::EditError> {
    d.dispatch(Command::InsertAction {
        slot: slot(d, left, right),
        node_id: id(node),
        action,
    })
}
fn components(source: Input) -> Action {
    act(
        "date.components",
        vec![("value", source)],
        vec![("year", "year"), ("month", "month"), ("day", "day")],
    )
    .unwrap()
}
fn execute(d: &WorkflowDraft, host: &HashMap<Id, Value>, stale: bool, cancel: bool) -> RunReport {
    let wire = d.to_bytes().unwrap();
    let before = d.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("exact persisted Date profiles must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let signal = StopSignal::default();
    let control = signal.control();
    if cancel {
        control.cancel();
    }
    let report = run(Request {
        workflow: &wire,
        workflow_id: d.editor().document().id(),
        revision: d.editor().document().revision(),
        revision_hash: if stale {
            [0; 32]
        } else {
            Sha256::digest(&wire).into()
        },
        generation: 37,
        inputs: host,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().history_state(), before);
    report
}
fn integer(report: &RunReport, key: &str, wanted: i64) -> bool {
    report.outputs.iter().any(|(id_, value)| {
        id_ == &id(key) && matches!(value,Value::Integer(actual) if *actual==wanted)
    })
}

#[test]
fn four_derived_dates_use_exact_prior_parse_boundary_add_and_atomic_components() {
    let mut d = draft();
    let nodes = [
        (
            "parse",
            None,
            act(
                "date.parse",
                vec![
                    ("text", Input::Text("29/02/2024".into())),
                    ("format", Input::Text("dd/MM/yyyy".into())),
                ],
                vec![("date", "parsed")],
            )
            .unwrap(),
        ),
        (
            "boundary",
            Some("parse"),
            act(
                "date.boundary",
                vec![
                    ("value", Input::Variable(id("source"))),
                    ("which", Input::Text("start_of_month".into())),
                ],
                vec![("date", "first")],
            )
            .unwrap(),
        ),
        (
            "add",
            Some("boundary"),
            act(
                "date.add",
                vec![
                    ("value", lit("2024-02-29")),
                    ("amount", Input::Integer(1)),
                    ("unit", Input::Text("day".into())),
                ],
                vec![("date", "added")],
            )
            .unwrap(),
        ),
        (
            "parts",
            Some("add"),
            components(Input::Variable(id("parsed"))),
        ),
        (
            "difference",
            Some("parts"),
            act(
                "date.difference",
                vec![
                    ("left", Input::Variable(id("first"))),
                    ("right", Input::Variable(id("added"))),
                ],
                vec![("days", "days")],
            )
            .unwrap(),
        ),
        (
            "comparison",
            Some("difference"),
            act(
                "date.compare",
                vec![
                    ("left", Input::Variable(id("parsed"))),
                    ("right", Input::Variable(id("added"))),
                    ("operator", Input::Text("lt".into())),
                ],
                vec![("result", "compare")],
            )
            .unwrap(),
        ),
        (
            "weekday_step",
            Some("comparison"),
            act(
                "date.weekday",
                vec![("value", Input::Variable(id("parsed")))],
                vec![("day", "weekday")],
            )
            .unwrap(),
        ),
        (
            "consumer",
            Some("weekday_step"),
            act(
                "number.add",
                vec![
                    ("left", Input::Variable(id("day"))),
                    ("right", Input::Integer(1)),
                ],
                vec![("result", "next")],
            )
            .unwrap(),
        ),
    ];
    for (node, left, action) in nodes {
        insert(&mut d, node, left, None, action).unwrap();
    }
    let host = HashMap::from([(id("source"), Value::Date(date("2024-02-29")))]);
    let report = execute(&d, &host, false, false);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.events.len(), 16);
    for (key, val) in [
        ("year", 2024),
        ("month", 2),
        ("day", 29),
        ("days", -29),
        ("weekday", 4),
        ("next", 30),
    ] {
        assert!(integer(&report, key, val), "{key}");
    }
    assert!(report
        .outputs
        .iter()
        .any(|(key, value)| key == &id("compare") && matches!(value, Value::Boolean(true))));
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| event.node == id("parts") && event.phase == Phase::Completed)
            .count(),
        1
    );
    let stale = execute(&d, &host, true, false);
    assert_eq!(stale.terminal, Terminal::Rejected(Failure::StaleRevision));
    assert!(stale.outputs.is_empty());
    let cancelled = execute(&d, &host, false, true);
    assert_eq!(cancelled.terminal, Terminal::Cancelled);
    assert!(cancelled.outputs.is_empty());
    let before = d.to_bytes().unwrap();
    d.dispatch(Command::SetBinding {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id("parts"),
        binding: Binding::Field {
            action: "date.components".into(),
            version: 1,
            change: Change::Input {
                key: "value".into(),
                value: Some(Input::Variable(id("added"))),
            },
        },
    })
    .unwrap();
    let report = execute(&d, &host, false, false);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(
        integer(&report, "month", 3) && integer(&report, "day", 1) && integer(&report, "next", 2)
    );
    d.dispatch(Command::Undo).unwrap();
    let mut a: serde_json::Value = serde_json::from_slice(&before).unwrap();
    let mut b: serde_json::Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
    a.as_object_mut().unwrap().remove("revision");
    b.as_object_mut().unwrap().remove("revision");
    assert_eq!(a, b);
}

#[test]
fn date_components_budget_failure_refuses_whole_batch_and_no_fake_coercion() {
    let mut d = draft();
    let before = d.to_bytes().unwrap();
    assert!(insert(
        &mut d,
        "forward",
        None,
        None,
        components(Input::Variable(id("unwritten")))
    )
    .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    assert!(act(
        "date.components",
        vec![("value", lit("2024-02-29"))],
        vec![("year", "year"), ("month", "month"), ("day", "month")]
    )
    .is_err());
    assert!(act(
        "date.weekday",
        vec![("value", Input::Text("2024-02-29".into()))],
        vec![("day", "weekday")]
    )
    .is_err());
    // Host input 8190 bytes + seven exact trim outputs of 8190 = 65520.
    // A complete 24-byte components batch refuses with only 16 bytes left.
    let mut left = None;
    let names = [
        "fill0", "fill1", "fill2", "fill3", "fill4", "fill5", "fill6",
    ];
    for name in names {
        let trim = act(
            "text.trim",
            vec![("text", Input::Variable(id("text_input")))],
            vec![("text", "text_out")],
        )
        .unwrap();
        insert(&mut d, name, left, None, trim).unwrap();
        left = Some(name);
    }
    insert(&mut d, "parts", left, None, components(lit("0001-01-01"))).unwrap();
    let report = execute(
        &d,
        &HashMap::from([(id("text_input"), Value::Text("x".repeat(8190)))]),
        false,
        false,
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::Limit));
    assert!(report.outputs.is_empty());
    assert!(report
        .events
        .iter()
        .any(|event| event.node == id("parts") && event.phase == Phase::Started));
    assert!(!report
        .events
        .iter()
        .any(|event| event.node == id("parts") && event.phase == Phase::Completed));
}

#[test]
fn composed_v37_date_list_integer_text_share_definite_assignment_and_one_wire() {
    let mut d = WorkflowDraft::new(
        "V37 typed family interoperability",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("cross_family"),
                1,
                vec![],
                vec![
                    var("year", Scalar::Integer, Scope::Local),
                    var("month", Scalar::Integer, Scope::Local),
                    var("day", Scalar::Integer, Scope::Local),
                    var("parts", Scalar::List, Scope::Local),
                    var("count", Scalar::Integer, Scope::Local),
                    var("index", Scalar::Integer, Scope::Local),
                    var("part", Scalar::Text, Scope::Local),
                    var("result", Scalar::Text, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    );
    let actions = [
        (
            "components",
            act(
                "date.components",
                vec![("value", lit("2024-01-02"))],
                vec![("year", "year"), ("month", "month"), ("day", "day")],
            )
            .unwrap(),
        ),
        (
            "split",
            act(
                "text.split",
                vec![
                    ("text", Input::Text("a|é|cà".into())),
                    ("delimiter", Input::Text("|".into())),
                ],
                vec![("parts", "parts")],
            )
            .unwrap(),
        ),
        (
            "length",
            act(
                "list.length",
                vec![("parts", Input::Variable(id("parts")))],
                vec![("length", "count")],
            )
            .unwrap(),
        ),
        (
            "clamp",
            act(
                "number.clamp",
                vec![
                    ("value", Input::Variable(id("count"))),
                    ("min", Input::Integer(0)),
                    ("max", Input::Variable(id("day"))),
                ],
                vec![("result", "index")],
            )
            .unwrap(),
        ),
        (
            "get",
            act(
                "list.get",
                vec![
                    ("parts", Input::Variable(id("parts"))),
                    ("index", Input::Variable(id("index"))),
                ],
                vec![("text", "part")],
            )
            .unwrap(),
        ),
        (
            "repeat",
            act(
                "text.repeat",
                vec![
                    ("text", Input::Variable(id("part"))),
                    ("count", Input::Variable(id("day"))),
                ],
                vec![("text", "result")],
            )
            .unwrap(),
        ),
    ];
    let mut left = None;
    for (name, action) in actions {
        d.dispatch(Command::InsertAction {
            slot: slot(&d, left, None),
            node_id: id(name),
            action,
        })
        .unwrap();
        left = Some(name);
    }
    let wire = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("exact V37 wire reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let control = StopSignal::default().control();
    let report = run(Request {
        workflow: &wire,
        workflow_id: reopened.editor().document().id(),
        revision: reopened.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 37,
        inputs: &HashMap::new(),
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(
        matches!(&report.outputs[..],[(key,Value::Text(value))] if key==&id("result") && value=="càcà")
    );
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().history_state(), history);
}
