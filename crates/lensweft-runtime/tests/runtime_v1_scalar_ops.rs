use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Request, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn var(s: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: "Shared caption".into(),
        scope,
        ty,
    }
}
fn action(
    action: &str,
    inputs: Vec<(&str, Input)>,
    out: &str,
) -> Result<Action, lensweft_editor::EditError> {
    Action::catalog(
        action,
        1,
        Bindings {
            inputs: inputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            outputs: [("result".into(), id(out))].into(),
        },
    )
}
fn append(
    d: &mut WorkflowDraft,
    node: &str,
    act: Action,
) -> Result<(), lensweft_editor::EditError> {
    let doc = d.editor().document();
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: doc.id().clone(),
            revision: doc.revision(),
            scope: vec![],
            left: doc.body().last().map(|n| n.id().clone()),
            right: None,
        },
        node_id: id(node),
        action: act,
    })
}
fn draft() -> WorkflowDraft {
    let mut vars = vec![
        var("left", Scalar::Integer, Scope::Input),
        var("right", Scalar::Integer, Scope::Input),
        var("flag", Scalar::Boolean, Scope::Input),
    ];
    for n in ["sum", "delta", "product", "quotient"] {
        vars.push(var(n, Scalar::Integer, Scope::Output));
    }
    for n in ["comparison", "both", "either", "negated"] {
        vars.push(var(n, Scalar::Boolean, Scope::Output));
    }
    WorkflowDraft::new(
        "Typed scalars",
        EditorSession::new(
            WorkflowDocument::with_variables(id("scalars"), 1, vec![], vars).unwrap(),
        ),
    )
}
fn binary_int() -> Vec<(&'static str, Input)> {
    vec![
        ("left", Input::Variable(id("left"))),
        ("right", Input::Variable(id("right"))),
    ]
}
fn actual(d: &WorkflowDraft, host: &HashMap<Id, Value>) -> lensweft_runtime::runtime_v1::RunReport {
    let wire = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("typed scalar must reopen losslessly")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let history = d.editor().undo_depth();
    let control = StopSignal::default().control();
    let report = run(Request {
        workflow: &wire,
        workflow_id: d.editor().document().id(),
        revision: d.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 41,
        inputs: host,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().undo_depth(), history);
    report
}

#[test]
fn eight_exact_integer_boolean_actions_author_and_run_in_one_pinned_workflow() {
    let mut d = draft();
    for (node, action_id, out) in [
        ("add", "number.add", "sum"),
        ("sub", "number.subtract", "delta"),
        ("mul", "number.multiply", "product"),
        ("div", "number.divide", "quotient"),
    ] {
        append(&mut d, node, action(action_id, binary_int(), out).unwrap()).unwrap();
    }
    let mut comparison = binary_int();
    comparison.push(("operator", Input::Text("lt".into())));
    append(
        &mut d,
        "compare",
        action("number.compare", comparison, "comparison").unwrap(),
    )
    .unwrap();
    for (node, action_id, out) in [
        ("and", "boolean.and", "both"),
        ("or", "boolean.or", "either"),
    ] {
        append(
            &mut d,
            node,
            action(
                action_id,
                vec![
                    ("left", Input::Variable(id("flag"))),
                    ("right", Input::Boolean(false)),
                ],
                out,
            )
            .unwrap(),
        )
        .unwrap();
    }
    append(
        &mut d,
        "not",
        action(
            "boolean.not",
            vec![("value", Input::Variable(id("flag")))],
            "negated",
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(d.editor().undo_depth(), 8);
    let host = HashMap::from([
        (id("left"), Value::Integer(-7)),
        (id("right"), Value::Integer(3)),
        (id("flag"), Value::Boolean(true)),
    ]);
    let report = actual(&d, &host);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.events.len(), 16);
    let map = report
        .outputs
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect::<HashMap<_, _>>();
    for (key, wanted) in [
        ("sum", -4i64),
        ("delta", -10),
        ("product", -21),
        ("quotient", -2),
    ] {
        assert!(matches!(map.get(key),Some(Value::Integer(value)) if *value==wanted));
    }
    for (key, wanted) in [
        ("comparison", true),
        ("both", false),
        ("either", true),
        ("negated", false),
    ] {
        assert!(matches!(map.get(key),Some(Value::Boolean(value)) if *value==wanted));
    }
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().undo_depth(), 7);
}

#[test]
fn scalar_invalid_literals_and_dynamic_overflow_fail_without_partial_publication() {
    for (op, a, b) in [
        ("number.add", i64::MAX, 1),
        ("number.subtract", i64::MIN, 1),
        ("number.multiply", i64::MAX, 2),
        ("number.divide", i64::MIN, -1),
        ("number.divide", 5, 0),
    ] {
        assert!(action(
            op,
            vec![("left", Input::Integer(a)), ("right", Input::Integer(b))],
            "sum"
        )
        .is_err());
    }
    assert!(action(
        "number.add",
        vec![("left", Input::Boolean(true)), ("right", Input::Integer(1))],
        "sum"
    )
    .is_err());
    assert!(action(
        "number.compare",
        vec![
            ("left", Input::Integer(0)),
            ("right", Input::Integer(1)),
            ("operator", Input::Text("LT".into()))
        ],
        "comparison"
    )
    .is_err());
    let mut d = draft();
    append(
        &mut d,
        "first",
        action(
            "boolean.not",
            vec![("value", Input::Boolean(false))],
            "both",
        )
        .unwrap(),
    )
    .unwrap();
    append(
        &mut d,
        "overflow",
        action("number.add", binary_int(), "sum").unwrap(),
    )
    .unwrap();
    let host = HashMap::from([
        (id("left"), Value::Integer(i64::MAX)),
        (id("right"), Value::Integer(1)),
    ]);
    let report = actual(&d, &host);
    assert_eq!(report.terminal, Terminal::Failed(Failure::InvalidBinding));
    assert!(report.outputs.is_empty());
    let wrong = HashMap::from([
        (id("left"), Value::Text("1".into())),
        (id("right"), Value::Integer(1)),
    ]);
    let report = actual(&d, &wrong);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
    assert!(report.outputs.is_empty() && report.events.is_empty());
}

fn set_v2(value: Input, destination: &str) -> Action {
    Action::catalog(
        "var.set",
        2,
        Bindings {
            inputs: [("value".into(), value)].into(),
            outputs: [("value".into(), id(destination))].into(),
        },
    )
    .unwrap()
}

#[test]
fn typed_set_add_compare_set_and_not_propagate_on_one_authored_revision() {
    let mut d = WorkflowDraft::new(
        "Typed propagation",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("scalars"),
                1,
                vec![],
                vec![
                    var("seed", Scalar::Integer, Scope::Local),
                    var("sum", Scalar::Integer, Scope::Output),
                    var("truth", Scalar::Boolean, Scope::Local),
                    var("stored", Scalar::Boolean, Scope::Local),
                    var("result", Scalar::Boolean, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    );
    append(&mut d, "seed-action", set_v2(Input::Integer(4), "seed")).unwrap();
    append(
        &mut d,
        "add",
        action(
            "number.add",
            vec![
                ("left", Input::Variable(id("seed"))),
                ("right", Input::Integer(3)),
            ],
            "sum",
        )
        .unwrap(),
    )
    .unwrap();
    append(
        &mut d,
        "compare",
        action(
            "number.compare",
            vec![
                ("left", Input::Variable(id("sum"))),
                ("right", Input::Integer(7)),
                ("operator", Input::Text("eq".into())),
            ],
            "truth",
        )
        .unwrap(),
    )
    .unwrap();
    append(
        &mut d,
        "set-bool",
        set_v2(Input::Variable(id("truth")), "stored"),
    )
    .unwrap();
    append(
        &mut d,
        "negate",
        action(
            "boolean.not",
            vec![("value", Input::Variable(id("stored")))],
            "result",
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(d.editor().undo_depth(), 5);
    let report = actual(&d, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.events.len(), 10);
    assert!(report
        .outputs
        .iter()
        .any(|(k, v)| k == &id("sum") && matches!(v, Value::Integer(7))));
    assert!(report
        .outputs
        .iter()
        .any(|(k, v)| k == &id("result") && matches!(v, Value::Boolean(false))));
    assert_eq!(report.outputs.len(), 2);
    let forged = actual(&d, &HashMap::from([(id("stored"), Value::Boolean(false))]));
    assert_ne!(forged.terminal, Terminal::Succeeded);
    assert!(forged.outputs.is_empty());
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().undo_depth(), 4);
}
