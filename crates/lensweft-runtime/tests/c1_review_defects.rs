//! Independent review: each test states the behaviour the contract asks for and
//! fails on the reviewed head.
use lensweft_editor::{
    workflow::{decode, JsonValue, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Date, EditorSession, Id, Input, Node, Scalar, Scope, Variable,
    WorkflowDocument,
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
        name: s.into(),
        ty,
        scope,
    }
}
fn text(s: &str) -> Input {
    Input::Text(s.into())
}
fn node(
    name: &str,
    action: &str,
    version: u32,
    inputs: &[(&str, Input)],
    out: (&str, &str),
) -> Node {
    Node::Action {
        id: id(name),
        action: Action::catalog(
            action,
            version,
            Bindings {
                inputs: inputs
                    .iter()
                    .map(|(k, v)| ((*k).into(), v.clone()))
                    .collect(),
                outputs: [(out.0.into(), id(out.1))].into(),
            },
        )
        .unwrap(),
    }
}
fn execute(body: Vec<Node>, vars: Vec<Variable>, inputs: HashMap<Id, Value>) -> RunReport {
    let doc = WorkflowDocument::with_variables(id("flow"), 1, body, vars).unwrap();
    let wire = WorkflowDraft::new("Flow", EditorSession::new(doc))
        .to_bytes()
        .unwrap();
    let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
        panic!("editable")
    };
    let doc = draft.editor().document();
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
fn split_over_the_part_limit_reports_limit_like_regex() {
    let out = || vec![var("parts", Scalar::List, Scope::Output)];
    let regex = execute(
        vec![node(
            "a",
            "text.regex",
            1,
            &[("text", text(&",".repeat(257))), ("pattern", text(","))],
            ("matches", "parts"),
        )],
        out(),
        HashMap::new(),
    );
    assert_eq!(regex.terminal, Terminal::Failed(Failure::Limit));
    let split = execute(
        vec![node(
            "a",
            "text.split",
            1,
            &[("text", text(&",".repeat(257))), ("delimiter", text(","))],
            ("parts", "parts"),
        )],
        out(),
        HashMap::new(),
    );
    assert_eq!(split.terminal, Terminal::Failed(Failure::Limit));
}
