//! Exercise the public authoring path, persisted bytes and one immutable run snapshot.
use lensweft_editor::{
    workflow::{open, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Branch, BranchStep, Command, Date, EditorSession, Id, IfV2Condition, Input,
    InsertionSlot, Node, Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Phase, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn var(s: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: s.into(),
        ty,
        scope,
    }
}
fn reference(s: &str) -> Input {
    Input::Variable(id(s))
}
fn action<const N: usize>(name: &str, inputs: [(&str, Input); N], output: (&str, &str)) -> Action {
    Action::catalog(
        name,
        1,
        Bindings {
            inputs: inputs
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
            outputs: [(output.0.into(), id(output.1))].into(),
        },
    )
    .unwrap()
}
fn slot(d: &WorkflowDraft, arm: Option<Branch>) -> InsertionSlot {
    let doc = d.editor().document();
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: arm
            .into_iter()
            .map(|branch| BranchStep {
                parent: id("choose"),
                branch,
            })
            .collect(),
        left: if arm.is_some() {
            None
        } else {
            doc.body().last().map(|n| n.id().clone())
        },
        right: None,
    }
}
fn insert(d: &mut WorkflowDraft, name: &str, arm: Option<Branch>, action: Action) {
    d.dispatch(Command::InsertAction {
        slot: slot(d, arm),
        node_id: id(name),
        action,
    })
    .unwrap();
}
fn execute(d: &WorkflowDraft, inputs: HashMap<Id, Value>) -> RunReport {
    let wire = d.to_bytes().unwrap();
    let doc = d.editor().document();
    run(Request {
        workflow: &wire,
        workflow_id: doc.id(),
        revision: doc.revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 1,
        inputs: &inputs,
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}

#[test]
fn saved_number_date_and_list_choose_both_arms_from_a_computed_boolean() {
    let vars = vec![
        var("month_end", Scalar::Date, Scope::Output),
        var("weekday", Scalar::Integer, Scope::Local),
        var("sum", Scalar::Integer, Scope::Output),
        var("parts", Scalar::List, Scope::Output),
        var("flag", Scalar::Boolean, Scope::Output),
        var("choice", Scalar::Text, Scope::Local),
        var("result", Scalar::Text, Scope::Output),
    ];
    let doc = WorkflowDocument::with_variables(id("flow"), 1, vec![], vars).unwrap();
    let mut d = WorkflowDraft::new("Calendar", EditorSession::new(doc));
    for variable in [
        var("day", Scalar::Date, Scope::Input),
        var("offset", Scalar::Integer, Scope::Input),
    ] {
        d.dispatch(Command::DeclareWorkflowInput {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            variable,
        })
        .unwrap();
    }
    insert(
        &mut d,
        "boundary",
        None,
        action(
            "date.boundary",
            [
                ("value", reference("day")),
                ("which", Input::Text("end_of_month".into())),
            ],
            ("date", "month_end"),
        ),
    );
    insert(
        &mut d,
        "weekday_step",
        None,
        action(
            "date.weekday",
            [("value", reference("month_end"))],
            ("day", "weekday"),
        ),
    );
    insert(
        &mut d,
        "add",
        None,
        action(
            "number.add",
            [
                ("left", reference("weekday")),
                ("right", reference("offset")),
            ],
            ("result", "sum"),
        ),
    );
    insert(
        &mut d,
        "split",
        None,
        action(
            "text.split",
            [
                ("text", Input::Text(" Có | Không ".into())),
                ("delimiter", Input::Text("|".into())),
            ],
            ("parts", "parts"),
        ),
    );
    insert(
        &mut d,
        "compare",
        None,
        action(
            "number.compare",
            [
                ("left", reference("sum")),
                ("operator", Input::Text("gt".into())),
                ("right", Input::Integer(4)),
            ],
            ("result", "flag"),
        ),
    );
    d.dispatch(Command::InsertIfV2 {
        slot: slot(&d, None),
        node_id: id("choose"),
        condition: IfV2Condition::Variable(id("flag")),
    })
    .unwrap();
    for (branch, name, index) in [(Branch::Then, "yes", 0), (Branch::Else, "no", 1)] {
        insert(
            &mut d,
            name,
            Some(branch),
            action(
                "list.get",
                [
                    ("parts", reference("parts")),
                    ("index", Input::Integer(index)),
                ],
                ("text", "choice"),
            ),
        );
    }
    // This read is admitted only after both branches have assigned choice.
    insert(
        &mut d,
        "trim",
        None,
        action(
            "text.trim",
            [("text", reference("choice"))],
            ("text", "result"),
        ),
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("calendar.json");
    let before = d.to_bytes().unwrap();
    d.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(saved) = open(&path).unwrap() else {
        panic!("typed workflow must reopen")
    };
    assert_eq!(saved.to_bytes().unwrap(), before);
    for (offset, arm, selected, skipped, expected) in [
        (1, Branch::Then, "yes", "no", "Có"),
        (0, Branch::Else, "no", "yes", "Không"),
    ] {
        let report = execute(
            &saved,
            HashMap::from([
                (id("day"), Value::Date(Date::new(2024, 2, 1).unwrap())),
                (id("offset"), Value::Integer(offset)),
            ]),
        );
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert!(matches!(report.outputs.as_slice(), [
            (a,Value::Date(date)),(b,Value::Integer(sum)),(c,Value::ListText(parts)),(f,Value::Boolean(flag)),(r,Value::Text(result))
        ] if a==&id("month_end") && *date==Date::new(2024,2,29).unwrap()
            && b==&id("sum") && *sum==4+offset && c==&id("parts") && parts==&[" Có "," Không "]
            && f==&id("flag") && *flag==(arm==Branch::Then) && r==&id("result") && result==expected));
        let selections: Vec<_> = report
            .events
            .iter()
            .filter_map(|e| match e.phase {
                Phase::Selected(branch) => Some((&e.node, branch)),
                _ => None,
            })
            .collect();
        assert_eq!(selections, vec![(&id("choose"), arm)]);
        assert!(report
            .events
            .iter()
            .any(|e| e.node == id(selected) && e.phase == Phase::Completed));
        assert!(report.events.iter().all(|e| e.node != id(skipped)));
        assert_eq!(saved.to_bytes().unwrap(), before);
    }
}

#[test]
fn host_boolean_and_inactive_arm_are_both_checked_before_the_first_event() {
    let trim = |name: &str, source| Node::Action {
        id: id(name),
        action: action("text.trim", [("text", source)], ("text", "result")),
    };
    let doc = WorkflowDocument::with_variables(
        id("flow"),
        1,
        vec![
            trim("first", Input::Text("first".into())),
            Node::IfV2 {
                id: id("choose"),
                condition: IfV2Condition::Variable(id("flag")),
                then_body: vec![trim("yes", Input::Text("then".into()))],
                else_body: vec![trim("no", reference("fallback"))],
            },
        ],
        vec![
            var("result", Scalar::Text, Scope::Output),
            var("flag", Scalar::Boolean, Scope::Input),
            var("fallback", Scalar::Text, Scope::Input),
        ],
    )
    .unwrap();
    let d = WorkflowDraft::new("Input", EditorSession::new(doc));
    let fallback = || (id("fallback"), Value::Text("else".into()));
    for (inputs, rejected) in [
        (HashMap::from([fallback()]), "choose"),
        (HashMap::from([(id("flag"), Value::Boolean(true))]), "no"),
    ] {
        let report = execute(&d, inputs);
        assert_eq!(report.terminal, Terminal::Rejected(Failure::MissingValue));
        assert_eq!(report.rejected_node, Some(id(rejected)));
        assert!(report.events.is_empty() && report.outputs.is_empty());
    }
    for (flag, arm, want) in [(true, Branch::Then, "then"), (false, Branch::Else, "else")] {
        let report = execute(
            &d,
            HashMap::from([(id("flag"), Value::Boolean(flag)), fallback()]),
        );
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(report.events[3].phase, Phase::Selected(arm));
        assert!(matches!(report.outputs.as_slice(), [(_,Value::Text(s))] if s==want));
    }
}
