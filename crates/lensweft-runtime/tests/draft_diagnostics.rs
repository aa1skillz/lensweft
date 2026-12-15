//! Public preflight API against literal-control-flow oracles. No execution grants.
use lensweft_editor::{Action, Branch, BranchStep, Id, Node, WorkflowDocument};
use lensweft_runtime::simulation::{Diagnostic, Location, Outcome, Plan, Problem, Status};
use lensweft_wait::StopSignal;

fn id(key: &str) -> Id {
    Id::new(key).unwrap()
}

fn log(key: &str, message: &str) -> Node {
    Node::Action {
        id: id(key),
        action: Action::Log {
            message: message.to_owned(),
        },
    }
}

fn split(key: &str, condition: bool, then_body: Vec<Node>, else_body: Vec<Node>) -> Node {
    Node::If {
        id: id(key),
        condition,
        then_body,
        else_body,
    }
}

fn document(body: Vec<Node>) -> WorkflowDocument {
    WorkflowDocument::new(id("draft"), 42, body).unwrap()
}

fn edge(parent: &str, branch: Branch) -> BranchStep {
    BranchStep {
        parent: id(parent),
        branch,
    }
}

#[test]
fn first_bypass_wins_even_when_inner_condition_would_choose_that_arm() {
    use Branch::{Else, Then};
    use Location::{Active, Inactive, Main};
    let draft = document(vec![
        split(
            "outer",
            false,
            vec![split(
                "inside_skipped",
                true,
                vec![log("a", "")],
                vec![log("b", " ")],
            )],
            vec![
                split(
                    "inside_chosen",
                    false,
                    vec![log("c", "\t")],
                    vec![log("d", "\n")],
                ),
                log("e", ""),
            ],
        ),
        log("tail", ""),
    ]);

    let expected = [
        ("a", Inactive(edge("outer", Then))),
        ("b", Inactive(edge("outer", Then))),
        ("c", Inactive(edge("inside_chosen", Then))),
        ("d", Active(edge("inside_chosen", Else))),
        ("e", Active(edge("outer", Else))),
        ("tail", Main),
    ]
    .map(|(key, location)| Diagnostic {
        problem: Problem::Blank(id(key)),
        location,
    });
    assert_eq!(Plan::diagnose(&draft, &[]).unwrap_err(), expected);
    assert_eq!(
        Plan::validate_all(&draft, &[]).unwrap_err(),
        expected.map(|d| d.problem)
    );
}

#[test]
fn repairing_an_inactive_log_rechecks_the_shared_byte_budget_before_simulation() {
    use lensweft_editor::{Binding, Command, EditError, EditorSession};

    // Leave exactly three UTF-8 bytes for a legacy blank in the skipped arm.
    let mut editor = EditorSession::new(document(vec![split(
        "gate",
        true,
        vec![log("active", &"x".repeat(8192 - 3))],
        vec![log("repair", "\u{3000}")],
    )]));
    let fix = |revision, value: &str| Command::SetBinding {
        workflow: id("draft"),
        revision,
        node_id: id("repair"),
        binding: Binding::LogMessage(value.into()),
    };
    let blocked = |editor: &EditorSession, problem| {
        assert_eq!(
            Plan::diagnose(editor.document(), &[]).unwrap_err(),
            [Diagnostic {
                problem,
                location: Location::Inactive(edge("gate", Branch::Else)),
            }]
        );
    };
    blocked(&editor, Problem::Blank(id("repair")));
    editor.dispatch(fix(42, "Đ12")).unwrap();
    blocked(&editor, Problem::TooMuchText(id("repair")));
    editor.dispatch(Command::Undo).unwrap();
    assert!(matches!(
        editor.dispatch(fix(42, "OK")),
        Err(EditError::StaleRevision { .. })
    ));
    blocked(&editor, Problem::Blank(id("repair")));

    editor.dispatch(fix(44, "Đ1")).unwrap();
    let plan = || Plan::diagnose(editor.document(), &[]).unwrap();
    let stop = StopSignal::default();
    let mut run = plan().start(&stop);
    assert_eq!((run.plan().revision(), run.plan().count()), (45, 2));
    assert_eq!(run.advance(), Status::Running);
    stop.stop();
    assert_eq!(run.advance(), Status::Stopped);
    assert_eq!(run.results().len(), 1);
    assert_eq!(run.results()[0].id, id("gate"));

    let mut fresh = plan().start(&StopSignal::default());
    assert_eq!(fresh.advance(), Status::Running);
    assert_eq!(fresh.advance(), Status::Complete);
    assert_eq!(fresh.results()[1].id, id("active"));
    assert_eq!(fresh.results()[1].outcome, Outcome::Message(None));
}

#[test]
fn early_cutoff_retains_location_without_values_or_a_partial_plan() {
    let draft = document(vec![split(
        "gate",
        true,
        vec![log("good", "x")],
        vec![log("large", &"é".repeat(4096)), log("unseen", "")],
    )]);
    assert_eq!(
        Plan::diagnose(&draft, &[]).unwrap_err(),
        [Diagnostic {
            problem: Problem::TooMuchText(id("large")),
            location: Location::Inactive(edge("gate", Branch::Else)),
        }]
    );
    let mut body = (0..63)
        .map(|i| log(&format!("str_{i}"), "not a public fixture"))
        .collect::<Vec<_>>();
    body.push(split("gate", true, vec![log("overflow", "")], vec![]));
    assert_eq!(
        Plan::diagnose(&document(body), &[]).unwrap_err(),
        [Diagnostic {
            problem: Problem::TooManyNodes(id("overflow")),
            location: Location::Active(edge("gate", Branch::Then)),
        }]
    );
}

#[test]
fn valid_nested_path_still_masks_and_runs_only_the_selected_literal_steps() {
    let draft = document(vec![
        split(
            "outer",
            false,
            vec![split(
                "unreachable",
                true,
                vec![log("skipped", "public")],
                vec![],
            )],
            vec![split(
                "inner",
                true,
                vec![log("actual", "private")],
                vec![log("other", "public")],
            )],
        ),
        log("tail", "public"),
    ]);
    let plan = Plan::diagnose(&draft, &["public"]).unwrap();
    assert_eq!((plan.revision(), plan.count()), (42, 4));
    let mut test = plan.start(&StopSignal::default());
    for _ in 0..3 {
        assert_eq!(test.advance(), Status::Running);
    }
    assert_eq!(test.advance(), Status::Complete);
    assert_eq!(
        test.results()
            .iter()
            .map(|s| (s.id.as_str(), &s.outcome))
            .collect::<Vec<_>>(),
        [
            ("outer", &Outcome::Branch(false)),
            ("inner", &Outcome::Branch(true)),
            ("actual", &Outcome::Message(None)),
            ("tail", &Outcome::Message(Some("public")))
        ]
    );
}

#[test]
fn incomplete_text_keeps_field_order_and_location_without_exposing_literals() {
    use lensweft_editor::{Bindings, Input, Scalar, Scope, TextField, Variable};
    let step = Node::Action {
        id: id("change"),
        action: Action::catalog(
            "text.replace",
            1,
            Bindings {
                inputs: [
                    ("text", "\u{2003}"),
                    ("from", ""),
                    ("to", "private replacement"),
                ]
                .map(|(key, value)| (key.into(), Input::Text(value.into())))
                .into(),
                outputs: [("text".into(), id("out"))].into(),
            },
        )
        .unwrap(),
    };
    let doc = WorkflowDocument::with_variables(
        id("draft"),
        5,
        vec![split("gate", true, vec![log("ok", "public")], vec![step])],
        vec![Variable {
            id: id("out"),
            name: "Result".into(),
            ty: Scalar::Text,
            scope: Scope::Output,
        }],
    )
    .unwrap();
    let reports = Plan::diagnose(&doc, &["public"]).unwrap_err();
    assert_eq!(
        reports,
        [
            Problem::BlankInput(id("change"), TextField::Source),
            Problem::BlankInput(id("change"), TextField::Find),
            Problem::Unsupported(id("change"), "text.replace"),
        ]
        .map(|problem| Diagnostic {
            problem,
            location: Location::Inactive(edge("gate", Branch::Else))
        })
    );
    assert!(!format!("{reports:?}").contains("private replacement"));
}
