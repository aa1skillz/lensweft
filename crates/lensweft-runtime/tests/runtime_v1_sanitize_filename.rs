//! Canonical authored, effect-free filename suggestions through Runtime V1.
//! These are Text values, never FilePaths or access grants.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Phase, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn text_var(key: &str, scope: Scope) -> Variable {
    Variable {
        id: id(key),
        name: "Same caption".into(),
        ty: Scalar::Text,
        scope,
    }
}

fn draft(source: Input) -> WorkflowDraft {
    let document = WorkflowDocument::with_variables(
        id("suggest"),
        1,
        vec![],
        vec![
            text_var("source", Scope::Input),
            text_var("candidate", Scope::Output),
        ],
    )
    .unwrap();
    let mut draft = WorkflowDraft::new("Filename suggestion", EditorSession::new(document));
    let action = Action::catalog(
        "text.sanitize_filename",
        1,
        Bindings {
            inputs: [("text".into(), source)].into(),
            outputs: [("name".into(), id("candidate"))].into(),
        },
    )
    .unwrap();
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("suggest"),
                revision: 1,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("sanitize"),
            action,
        })
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    draft
}

fn run_draft(draft: &WorkflowDraft, inputs: &HashMap<Id, Value>) -> RunReport {
    let wire = draft.to_bytes().unwrap();
    let pin = Sha256::digest(&wire).into();
    let control = StopSignal::default().control();
    run(Request {
        workflow: &wire,
        workflow_id: draft.editor().document().id(),
        revision: draft.editor().document().revision(),
        revision_hash: pin,
        generation: 5,
        inputs,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}

#[test]
fn authored_sanitize_literal_and_input_reference_publish_only_exact_name() {
    let cases = [
        (
            Input::Text("Đơn:2026/08?.csv. ".into()),
            HashMap::new(),
            "Đơn_2026_08_.csv",
        ),
        (
            Input::Variable(id("source")),
            HashMap::from([(id("source"), Value::Text("CON.txt".into()))]),
            "_CON.txt",
        ),
    ];
    for (source, inputs, expected) in cases {
        let draft = draft(source);
        let wire = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!("canonical Sanitize must reopen as editable");
        };
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        let report = run_draft(&reopened, &inputs);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(report.rejected_node, None);
        assert_eq!(
            report
                .events
                .iter()
                .map(|event| (event.node.as_str(), event.phase))
                .collect::<Vec<_>>(),
            [("sanitize", Phase::Started), ("sanitize", Phase::Completed)]
        );
        assert!(matches!(&report.outputs[..], [(key, Value::Text(value))]
                if key == &id("candidate") && value == expected));
        assert_eq!(draft.to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        assert!(!reopened.editor().can_undo());
    }
}

#[test]
fn refused_sanitize_has_no_output_and_never_changes_the_draft() {
    let draft = draft(Input::Variable(id("source")));
    let wire = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    for (source, expected) in [
        (".. ".into(), Failure::InvalidBinding),
        ("📘".repeat(128), Failure::Limit),
    ] {
        let inputs = HashMap::from([(id("source"), Value::Text(source))]);
        let report = run_draft(&draft, &inputs);
        assert_eq!(report.terminal, Terminal::Failed(expected));
        assert!(report.outputs.is_empty());
        assert!(matches!(&report.events[..], [event]
                if event.node == id("sanitize") && event.phase == Phase::Started));
        assert_eq!(draft.to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
    }
    let report = run_draft(&draft, &HashMap::new());
    assert!(matches!(report.terminal, Terminal::Rejected(_)));
    assert!(report.outputs.is_empty());
    assert!(report.events.is_empty());
}

#[test]
fn authored_trim_sanitize_trim_carries_two_exact_prior_text_results() {
    let document = WorkflowDocument::with_variables(
        id("suggest"),
        1,
        vec![],
        vec![
            text_var("source", Scope::Input),
            text_var("trimmed", Scope::Local),
            text_var("candidate", Scope::Output),
            text_var("final", Scope::Output),
        ],
    )
    .unwrap();
    let mut draft = WorkflowDraft::new("Filename suggestion chain", EditorSession::new(document));
    for (node, left, action, input, key, output) in [
        ("first", None, "text.trim", "source", "text", "trimmed"),
        (
            "sanitize",
            Some("first"),
            "text.sanitize_filename",
            "trimmed",
            "name",
            "candidate",
        ),
        (
            "last",
            Some("sanitize"),
            "text.trim",
            "candidate",
            "text",
            "final",
        ),
    ] {
        let action = Action::catalog(
            action,
            1,
            Bindings {
                inputs: [("text".into(), Input::Variable(id(input)))].into(),
                outputs: [(key.into(), id(output))].into(),
            },
        )
        .unwrap();
        let revision = draft.editor().document().revision();
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: id("suggest"),
                    revision,
                    scope: vec![],
                    left: left.map(id),
                    right: None,
                },
                node_id: id(node),
                action,
            })
            .unwrap();
    }
    let wire = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("exact typed chain must reopen as editable");
    };
    let inputs = HashMap::from([(id("source"), Value::Text("  CON.txt ".into()))]);
    let result = run_draft(&reopened, &inputs);
    assert_eq!(result.terminal, Terminal::Succeeded);
    assert_eq!(
        result
            .events
            .iter()
            .map(|event| (event.node.as_str(), event.phase))
            .collect::<Vec<_>>(),
        [
            ("first", Phase::Started),
            ("first", Phase::Completed),
            ("sanitize", Phase::Started),
            ("sanitize", Phase::Completed),
            ("last", Phase::Started),
            ("last", Phase::Completed),
        ]
    );
    assert!(matches!(
        &result.outputs[..],
        [(candidate, Value::Text(name)), (final_id, Value::Text(final_text))]
            if candidate == &id("candidate") && final_id == &id("final")
            && name == "_CON.txt" && final_text == name
    ));
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 3);
}
