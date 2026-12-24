//! Second independent review: a limit reached inside a loop names that loop.
use lensweft_editor::{
    workflow::WorkflowDraft, Action, Bindings, EditorSession, Id, Input, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Phase, Request, Terminal};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn var(name: &str, ty: Scalar) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope: Scope::Local,
    }
}

fn step(node: &str, action: &str, inputs: &[(&str, &str)], output: (&str, &str)) -> Node {
    Node::Action {
        id: id(node),
        action: Action::catalog(
            action,
            1,
            Bindings {
                inputs: inputs
                    .iter()
                    .map(|(k, v)| ((*k).into(), Input::Text((*v).into())))
                    .collect(),
                outputs: [(output.0.into(), id(output.1))].into(),
            },
        )
        .unwrap(),
    }
}

#[test]
fn the_run_size_limit_reached_inside_a_loop_names_the_loop() {
    // 256 items, one step of 300 bytes each: well under the item and step limits.
    let list = vec!["a"; 256].join(",");
    let line = "x".repeat(300);
    let doc = WorkflowDocument::with_variables(
        id("flow"),
        1,
        vec![
            step(
                "split",
                "text.split",
                &[("text", &list), ("delimiter", ",")],
                ("parts", "parts"),
            ),
            Node::ForEach {
                id: id("each"),
                items: id("parts"),
                item: id("word"),
                cells: vec![],
                body: vec![step(
                    "line",
                    "text.trim",
                    &[("text", &line)],
                    ("text", "line_text"),
                )],
            },
        ],
        vec![
            var("parts", Scalar::List),
            var("word", Scalar::Text),
            var("line_text", Scalar::Text),
        ],
    )
    .unwrap();
    let wire = WorkflowDraft::new("Flow", EditorSession::new(doc))
        .to_bytes()
        .unwrap();
    let report = run(Request {
        workflow: &wire,
        workflow_id: &id("flow"),
        revision: 1,
        revision_hash: Sha256::digest(&wire).into(),
        generation: 1,
        inputs: &HashMap::new(),
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    });
    let rounds = report
        .events
        .iter()
        .filter(|e| matches!(e.phase, Phase::Iteration { .. }))
        .count();
    assert_eq!(report.terminal, Terminal::Failed(Failure::Limit));
    assert_eq!(
        report.rejected_node,
        Some(id("each")),
        "stopped in round {rounds} of 256 without naming the loop"
    );
}
