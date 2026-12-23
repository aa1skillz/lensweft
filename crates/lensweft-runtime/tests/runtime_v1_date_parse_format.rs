use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, Date, EditorSession, Id, Input, InsertionSlot, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn var(s: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: "Date".into(),
        scope,
        ty,
    }
}
fn authored(parse_fmt: &str, locale: Option<&str>) -> WorkflowDraft {
    let doc = WorkflowDocument::with_variables(
        id("date-flow"),
        1,
        vec![],
        vec![
            var("parsed", Scalar::Date, Scope::Output),
            var("formatted", Scalar::Text, Scope::Output),
            var("pattern", Scalar::Text, Scope::Input),
        ],
    )
    .unwrap();
    let mut d = WorkflowDraft::new("Dates", EditorSession::new(doc));
    let parse = Action::catalog(
        "date.parse",
        1,
        Bindings {
            inputs: [
                ("text".into(), Input::Text("29/02/2024".into())),
                ("format".into(), Input::Text(parse_fmt.into())),
            ]
            .into(),
            outputs: [("date".into(), id("parsed"))].into(),
        },
    )
    .unwrap();
    let mut fmt = vec![
        (
            "value".into(),
            Input::Date(Date::from_wire("2024-02-29").unwrap()),
        ),
        ("format".into(), Input::Variable(id("pattern"))),
    ];
    if let Some(locale) = locale {
        fmt.push(("locale".into(), Input::Text(locale.into())));
    }
    let format = Action::catalog(
        "date.format",
        1,
        Bindings {
            inputs: fmt.into_iter().collect(),
            outputs: [("text".into(), id("formatted"))].into(),
        },
    )
    .unwrap();
    for (node, left, action) in [
        ("parse", None, parse),
        ("format", Some(id("parse")), format),
    ] {
        let revision = d.editor().document().revision();
        d.dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("date-flow"),
                revision,
                scope: vec![],
                left,
                right: None,
            },
            node_id: id(node),
            action,
        })
        .unwrap();
    }
    d
}
fn actual(d: &WorkflowDraft, pattern: &str) -> lensweft_runtime::runtime_v1::RunReport {
    let wire = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("exact wire must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let control = StopSignal::default().control();
    let host = HashMap::from([(id("pattern"), Value::Text(pattern.into()))]);
    let report = run(Request {
        workflow: &wire,
        workflow_id: &id("date-flow"),
        revision: d.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 30,
        inputs: &host,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().undo_depth(), 2);
    report
}
#[test]
fn real_authored_parse_and_format_exact_closed_patterns() {
    let d = authored("dd/MM/yyyy", None);
    let r = actual(&d, "MM/dd/yyyy");
    assert_eq!(r.terminal, Terminal::Succeeded);
    assert_eq!(r.events.len(), 4);
    assert!(
        matches!(r.outputs.as_slice(),[(a,Value::Date(v)),(b,Value::Text(t))] if a==&id("parsed") && *v==Date::from_wire("2024-02-29").unwrap() && b==&id("formatted") && t=="02/29/2024")
    );
}
#[test]
fn unsupported_format_or_present_locale_does_not_publish_partial_result() {
    for (parse, locale, pattern) in [
        ("yyyy/MM/dd", None, "MM/dd/yyyy"),
        ("dd/MM/yyyy", Some("en-US"), "MM/dd/yyyy"),
        ("dd/MM/yyyy", None, "%Y-%m-%d"),
    ] {
        let d = authored(parse, locale);
        let r = actual(&d, pattern);
        assert_ne!(r.terminal, Terminal::Succeeded);
        assert!(r.outputs.is_empty());
    }
}

/// One supported step followed by the step under test, from saved bytes.
fn with_option(action: &str, option: Option<(&str, Input)>) -> RunReport {
    let (source, output, target) = match action {
        "date.parse" => (("text", Input::Text("2024-02-29".into())), "date", "day"),
        _ => (
            ("value", Input::Date(Date::from_wire("2024-02-29").unwrap())),
            "text",
            "label",
        ),
    };
    // The run refuses host values that no step declares.
    let host = match &option {
        Some((_, Input::Variable(reference))) => {
            HashMap::from([(reference.clone(), Value::Text("x".into()))])
        }
        _ => HashMap::new(),
    };
    let mut inputs = vec![source, ("format", Input::Text("yyyy-MM-dd".into()))];
    inputs.extend(option);
    let step =
        |name: &str, action: &str, version, inputs: Vec<(&str, Input)>, out: (&str, &str)| {
            Node::Action {
                id: id(name),
                action: Action::catalog(
                    action,
                    version,
                    Bindings {
                        inputs: inputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
                        outputs: [(out.0.into(), id(out.1))].into(),
                    },
                )
                .unwrap(),
            }
        };
    let body = vec![
        step(
            "before",
            "var.set",
            1,
            vec![("value", Input::Text("x".into()))],
            ("value", "first"),
        ),
        step("dated", action, 1, inputs, (output, target)),
    ];
    let doc = WorkflowDocument::with_variables(
        id("date-flow"),
        1,
        body,
        vec![
            var("first", Scalar::Text, Scope::Output),
            var("day", Scalar::Date, Scope::Output),
            var("label", Scalar::Text, Scope::Output),
            var("pattern", Scalar::Text, Scope::Input),
        ],
    )
    .unwrap();
    let wire = WorkflowDraft::new("Dates", EditorSession::new(doc))
        .to_bytes()
        .unwrap();
    // Whatever the run says, the file opens and saves unchanged.
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("a stored option must stay editable")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    run(Request {
        workflow: &wire,
        workflow_id: &id("date-flow"),
        revision: 1,
        revision_hash: Sha256::digest(&wire).into(),
        generation: 1,
        inputs: &host,
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}

fn shown(report: &RunReport) -> Vec<(String, String)> {
    let text = |value: &Value| match value {
        Value::Text(text) => text.clone(),
        Value::Date(date) => date.to_string(),
        _ => panic!("only Text and Date outputs here"),
    };
    report
        .outputs
        .iter()
        .map(|(id, value)| (id.as_str().to_owned(), text(value)))
        .collect()
}

#[test]
fn a_blank_optional_date_field_runs_like_an_absent_one() {
    for (action, key) in [("date.parse", "timezone"), ("date.format", "locale")] {
        let absent = with_option(action, None);
        let blank = with_option(action, Some((key, Input::Text(String::new()))));
        assert_eq!(absent.terminal, Terminal::Succeeded, "{action}");
        assert_eq!(blank.terminal, Terminal::Succeeded, "{action}");
        assert_eq!(shown(&blank), shown(&absent), "{action}");
        assert_eq!(shown(&blank)[1].1, "2024-02-29", "{action}");
    }
}

#[test]
fn an_optional_date_value_the_run_cannot_honour_names_the_step_and_field() {
    for (action, key, value) in [
        ("date.parse", "timezone", Input::Text("UTC".into())),
        ("date.parse", "timezone", Input::Text(" ".into())),
        ("date.parse", "timezone", Input::Variable(id("pattern"))),
        ("date.format", "locale", Input::Text("vi-VN".into())),
        ("date.format", "locale", Input::Text("en-US".into())),
        ("date.format", "locale", Input::Variable(id("pattern"))),
    ] {
        let report = with_option(action, Some((key, value)));
        assert_eq!(
            report.terminal,
            Terminal::Rejected(Failure::UnsupportedOption(key)),
            "{action}"
        );
        assert_eq!(report.rejected_node, Some(id("dated")), "{action}");
        // Refused while planning: the supported first step did not run either.
        assert!(report.events.is_empty() && report.outputs.is_empty());
    }
}
