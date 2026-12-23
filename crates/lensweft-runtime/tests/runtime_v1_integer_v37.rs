//! V37 six exact checked Integer profiles through the original authored
//! workflow coordinator. No numeric coercion or Decimal surface.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditorSession, Id, Input,
    InsertionSlot, Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn variable(name: &str, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty: Scalar::Integer,
        scope,
    }
}
fn draft() -> WorkflowDraft {
    let mut variables = vec![
        variable("source", Scope::Input),
        variable("other", Scope::Input),
    ];
    variables.extend(
        ["abs", "neg", "rem", "min", "max", "clamp", "branch_value"]
            .into_iter()
            .map(|s| variable(s, Scope::Output)),
    );
    WorkflowDraft::new(
        "Checked integers",
        EditorSession::new(
            WorkflowDocument::with_variables(id("flow"), 1, vec![], variables).unwrap(),
        ),
    )
}
fn action(
    op: &str,
    args: Vec<(&str, Input)>,
    out: &str,
) -> Result<Action, lensweft_editor::EditError> {
    Action::catalog(
        op,
        1,
        Bindings {
            inputs: args
                .into_iter()
                .map(|(key, val)| (key.into(), val))
                .collect(),
            outputs: [("result".into(), id(out))].into(),
        },
    )
}
fn slot(d: &WorkflowDraft, scope: Vec<BranchStep>, left: Option<&str>) -> InsertionSlot {
    InsertionSlot {
        workflow: d.editor().document().id().clone(),
        revision: d.editor().document().revision(),
        scope,
        left: left.map(id),
        right: None,
    }
}
fn insert(
    d: &mut WorkflowDraft,
    node: &str,
    left: Option<&str>,
    op: Action,
) -> Result<(), lensweft_editor::EditError> {
    d.dispatch(Command::InsertAction {
        slot: slot(d, vec![], left),
        node_id: id(node),
        action: op,
    })
}
fn execute(d: &WorkflowDraft, host: &HashMap<Id, Value>, stale: bool, stop: bool) -> RunReport {
    let wire = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("exact authored Integer profiles reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let signal = StopSignal::default();
    let control = signal.control();
    if stop {
        signal.stop();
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
    assert_eq!(d.editor().history_state(), history);
    report
}

#[test]
fn v37_six_integer_operations_run_connected_prior_produced_workflow() {
    let mut d = draft();
    for (node, left, op, args, out) in [
        (
            "abs_node",
            None,
            "number.abs",
            vec![("value", Input::Variable(id("source")))],
            "abs",
        ),
        (
            "neg_node",
            Some("abs_node"),
            "number.negate",
            vec![("value", Input::Variable(id("abs")))],
            "neg",
        ),
        (
            "rem_node",
            Some("neg_node"),
            "number.remainder",
            vec![
                ("left", Input::Variable(id("neg"))),
                ("right", Input::Integer(5)),
            ],
            "rem",
        ),
        (
            "min_node",
            Some("rem_node"),
            "number.min",
            vec![
                ("left", Input::Variable(id("rem"))),
                ("right", Input::Integer(-3)),
            ],
            "min",
        ),
        (
            "max_node",
            Some("min_node"),
            "number.max",
            vec![
                ("left", Input::Variable(id("min"))),
                ("right", Input::Integer(12)),
            ],
            "max",
        ),
        (
            "clamp_node",
            Some("max_node"),
            "number.clamp",
            vec![
                ("value", Input::Variable(id("max"))),
                ("min", Input::Variable(id("rem"))),
                ("max", Input::Integer(7)),
            ],
            "clamp",
        ),
    ] {
        insert(&mut d, node, left, action(op, args, out).unwrap()).unwrap();
    }
    let host = HashMap::from([(id("source"), Value::Integer(-17))]);
    let report = execute(&d, &host, false, false);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.events.len(), 12);
    for (name, expected) in [
        ("abs", 17),
        ("neg", -17),
        ("rem", -2),
        ("min", -3),
        ("max", 12),
        ("clamp", 7),
    ] {
        assert!(report.outputs.iter().any(|(key, val)| key == &id(name)
            && matches!(val,Value::Integer(value) if *value==expected)));
    }
    let report = execute(&d, &host, true, false);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::StaleRevision));
    assert!(report.outputs.is_empty());
    let report = execute(&d, &host, false, true);
    assert_eq!(report.terminal, Terminal::Stopped);
    assert!(report.outputs.is_empty());
    let before = d.to_bytes().unwrap();
    let revision = d.editor().document().revision();
    d.dispatch(Command::SetBinding {
        workflow: id("flow"),
        revision,
        node_id: id("clamp_node"),
        binding: Binding::Field {
            action: "number.clamp".into(),
            version: 1,
            change: Change::Input {
                key: "max".into(),
                value: Some(Input::Integer(3)),
            },
        },
    })
    .unwrap();
    let report = execute(&d, &host, false, false);
    assert!(report
        .outputs
        .iter()
        .any(|(key, val)| key == &id("clamp") && matches!(val, Value::Integer(3))));
    d.dispatch(Command::Undo).unwrap();
    let mut expected: serde_json::Value = serde_json::from_slice(&before).unwrap();
    let mut actual: serde_json::Value = serde_json::from_slice(&d.to_bytes().unwrap()).unwrap();
    expected.as_object_mut().unwrap().remove("revision");
    actual.as_object_mut().unwrap().remove("revision");
    assert_eq!(expected, actual);
}

#[test]
fn checked_integer_v37_refuses_literal_and_dynamic_overflow_without_partial_outputs() {
    for (op, args) in [
        (
            "number.remainder",
            vec![
                ("left", Input::Integer(i64::MIN)),
                ("right", Input::Integer(-1)),
            ],
        ),
        (
            "number.remainder",
            vec![
                ("left", Input::Variable(id("source"))),
                ("right", Input::Integer(0)),
            ],
        ),
        ("number.abs", vec![("value", Input::Integer(i64::MIN))]),
        ("number.negate", vec![("value", Input::Integer(i64::MIN))]),
        (
            "number.clamp",
            vec![
                ("value", Input::Variable(id("source"))),
                ("min", Input::Integer(1)),
                ("max", Input::Integer(0)),
            ],
        ),
        (
            "number.min",
            vec![
                ("left", Input::Text("4".into())),
                ("right", Input::Integer(2)),
            ],
        ),
    ] {
        assert!(action(op, args, "rem").is_err());
    }
    for (op, args, source, other) in [
        (
            "number.remainder",
            vec![
                ("left", Input::Variable(id("source"))),
                ("right", Input::Variable(id("other"))),
            ],
            i64::MIN,
            -1,
        ),
        (
            "number.remainder",
            vec![
                ("left", Input::Variable(id("source"))),
                ("right", Input::Variable(id("other"))),
            ],
            7,
            0,
        ),
        (
            "number.abs",
            vec![("value", Input::Variable(id("source")))],
            i64::MIN,
            0,
        ),
        (
            "number.negate",
            vec![("value", Input::Variable(id("source")))],
            i64::MIN,
            0,
        ),
        (
            "number.clamp",
            vec![
                ("value", Input::Integer(3)),
                ("min", Input::Variable(id("source"))),
                ("max", Input::Variable(id("other"))),
            ],
            8,
            2,
        ),
    ] {
        let need_other = args
            .iter()
            .any(|(_, input)| input == &Input::Variable(id("other")));
        let mut d = draft();
        insert(
            &mut d,
            "first",
            None,
            action("number.abs", vec![("value", Input::Integer(-5))], "abs").unwrap(),
        )
        .unwrap();
        insert(
            &mut d,
            "bad",
            Some("first"),
            action(op, args, "rem").unwrap(),
        )
        .unwrap();
        let mut host = HashMap::from([(id("source"), Value::Integer(source))]);
        if need_other {
            host.insert(id("other"), Value::Integer(other));
        }
        let report = execute(&d, &host, false, false);
        assert_eq!(
            report.terminal,
            Terminal::Failed(Failure::InvalidBinding),
            "{op}"
        );
        assert!(report.outputs.is_empty());
    }
}

#[test]
fn v37_integer_prior_proof_requires_both_control_flow_paths_and_exact_scope() {
    let mut d = draft();
    d.dispatch(Command::InsertIf {
        slot: slot(&d, vec![], None),
        node_id: id("if"),
        condition: true,
    })
    .unwrap();
    let producer = |value| {
        action(
            "number.abs",
            vec![("value", Input::Integer(value))],
            "branch_value",
        )
        .unwrap()
    };
    d.dispatch(Command::InsertAction {
        slot: slot(
            &d,
            vec![BranchStep {
                parent: id("if"),
                branch: Branch::Then,
            }],
            None,
        ),
        node_id: id("then"),
        action: producer(-4),
    })
    .unwrap();
    let before = d.to_bytes().unwrap();
    assert!(insert(
        &mut d,
        "read",
        Some("if"),
        action(
            "number.negate",
            vec![("value", Input::Variable(id("branch_value")))],
            "neg"
        )
        .unwrap()
    )
    .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    d.dispatch(Command::InsertAction {
        slot: slot(
            &d,
            vec![BranchStep {
                parent: id("if"),
                branch: Branch::Else,
            }],
            None,
        ),
        node_id: id("else"),
        action: producer(-9),
    })
    .unwrap();
    insert(
        &mut d,
        "read",
        Some("if"),
        action(
            "number.negate",
            vec![("value", Input::Variable(id("branch_value")))],
            "neg",
        )
        .unwrap(),
    )
    .unwrap();
    let report = execute(&d, &HashMap::new(), false, false);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(report
        .outputs
        .iter()
        .any(|(key, val)| key == &id("neg") && matches!(val, Value::Integer(-4))));
}
