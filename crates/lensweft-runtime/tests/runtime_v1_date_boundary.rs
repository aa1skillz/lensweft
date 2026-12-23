use lensweft_catalog::MonthBoundary;
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, Date, EditorSession, Id, Input, InsertionSlot, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Phase, Request, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn date(s: &str) -> Date {
    Date::from_wire(s).unwrap()
}
fn variable(s: &str, scope: Scope, ty: Scalar) -> Variable {
    Variable {
        id: id(s),
        name: "Same caption".into(),
        ty,
        scope,
    }
}

fn authored(source: Input, which: MonthBoundary) -> WorkflowDraft {
    let mut draft = WorkflowDraft::new(
        "Calendar",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("calendar"),
                1,
                vec![],
                vec![
                    variable("source", Scope::Input, Scalar::Date),
                    variable("result", Scope::Output, Scalar::Date),
                ],
            )
            .unwrap(),
        ),
    );
    let action = Action::catalog(
        "date.boundary",
        1,
        Bindings {
            inputs: [
                ("value".into(), source),
                ("which".into(), Input::Text(which.wire().into())),
            ]
            .into(),
            outputs: [("date".into(), id("result"))].into(),
        },
    )
    .unwrap();
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("calendar"),
                revision: 1,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("boundary"),
            action,
        })
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    draft
}

fn actual_run(
    draft: &WorkflowDraft,
    host: &HashMap<Id, Value>,
    hash: Option<[u8; 32]>,
    cancelled: bool,
) -> lensweft_runtime::runtime_v1::RunReport {
    let wire = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("must reopen exact authored date");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let control = StopSignal::default().control();
    if cancelled {
        control.cancel();
    }
    let report = run(Request {
        workflow: &wire,
        workflow_id: &id("calendar"),
        revision: 2,
        revision_hash: hash.unwrap_or_else(|| Sha256::digest(&wire).into()),
        generation: 21,
        inputs: host,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().undo_depth(), 1);
    report
}

#[test]
fn authored_date_boundary_literal_and_exact_input_produce_typed_date() {
    for (source, which, host, expected) in [
        (
            Input::Date(date("2024-02-17")),
            MonthBoundary::End,
            HashMap::new(),
            date("2024-02-29"),
        ),
        (
            Input::Variable(id("source")),
            MonthBoundary::Start,
            HashMap::from([(id("source"), Value::Date(date("1900-02-28")))]),
            date("1900-02-01"),
        ),
        (
            Input::Date(date("9999-12-08")),
            MonthBoundary::End,
            HashMap::new(),
            date("9999-12-31"),
        ),
    ] {
        let draft = authored(source, which);
        let report = actual_run(&draft, &host, None, false);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert!(
            matches!(report.outputs.as_slice(), [(key, Value::Date(value))] if key == &id("result") && value == &expected)
        );
        assert_eq!(report.events.len(), 2);
        assert_eq!(report.events[0].phase, Phase::Started);
        assert_eq!(report.events[1].phase, Phase::Completed);
    }
}

#[test]
fn date_boundary_rejects_wrong_host_type_missing_stale_and_cancel_before_publication() {
    let draft = authored(Input::Variable(id("source")), MonthBoundary::End);
    for (host, pin, cancel, expected) in [
        (
            HashMap::new(),
            None,
            false,
            Terminal::Rejected(Failure::MissingValue),
        ),
        (
            HashMap::from([(id("source"), Value::Text("2024-02-17".into()))]),
            None,
            false,
            Terminal::Rejected(Failure::InvalidBinding),
        ),
        (
            HashMap::from([(id("source"), Value::Date(date("2024-02-17")))]),
            Some([0; 32]),
            false,
            Terminal::Rejected(Failure::StaleRevision),
        ),
        (
            HashMap::from([(id("source"), Value::Date(date("2024-02-17")))]),
            None,
            true,
            Terminal::Cancelled,
        ),
    ] {
        let report = actual_run(&draft, &host, pin, cancel);
        assert_eq!(report.terminal, expected);
        assert!(report.outputs.is_empty() && report.events.is_empty());
    }
}

fn authored_add(source: Input, amount: i64) -> WorkflowDraft {
    let mut draft = WorkflowDraft::new(
        "Calendar",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("calendar"),
                1,
                vec![],
                vec![
                    variable("source", Scope::Input, Scalar::Date),
                    variable("result", Scope::Output, Scalar::Date),
                ],
            )
            .unwrap(),
        ),
    );
    let action = Action::catalog(
        "date.add",
        1,
        Bindings {
            inputs: [
                ("value".into(), source),
                ("amount".into(), Input::Integer(amount)),
                ("unit".into(), Input::Text("day".into())),
            ]
            .into(),
            outputs: [("date".into(), id("result"))].into(),
        },
    )
    .unwrap();
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("calendar"),
                revision: 1,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("add"),
            action,
        })
        .unwrap();
    draft
}

#[test]
fn authored_calendar_day_add_uses_exact_signed_literal_and_typed_input() {
    for (source, amount, host, expected) in [
        (
            Input::Date(date("2024-02-28")),
            1i64,
            HashMap::new(),
            date("2024-02-29"),
        ),
        (
            Input::Variable(id("source")),
            -3,
            HashMap::from([(id("source"), Value::Date(date("2026-01-02")))]),
            date("2025-12-30"),
        ),
        (
            Input::Date(date("0001-01-01")),
            0,
            HashMap::new(),
            date("0001-01-01"),
        ),
    ] {
        let draft = authored_add(source, amount);
        let report = actual_run(&draft, &host, None, false);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert!(
            matches!(report.outputs.as_slice(), [(key, Value::Date(value))] if key == &id("result") && value == &expected)
        );
        assert_eq!(report.events.len(), 2);
    }
}

#[test]
fn deferred_calendar_add_overflow_refuses_without_output() {
    for (source, amount) in [
        (date("9999-12-31"), 1i64),
        (date("0001-01-01"), -1),
        (date("2024-09-01"), i64::MAX),
        (date("2024-09-01"), i64::MIN),
    ] {
        let draft = authored_add(Input::Variable(id("source")), amount);
        let host = HashMap::from([(id("source"), Value::Date(source))]);
        let report = actual_run(&draft, &host, None, false);
        assert_eq!(report.terminal, Terminal::Failed(Failure::InvalidBinding));
        assert!(report.outputs.is_empty());
        assert_eq!(report.events.len(), 1);
        assert_eq!(report.events[0].phase, Phase::Started);
    }
}
