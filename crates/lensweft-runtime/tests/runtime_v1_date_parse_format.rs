use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, Date, EditorSession, Id, Input, InsertionSlot, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Request, Terminal, Value};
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
