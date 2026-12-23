//! Split and Regex make at most 256 parts and report the same limit beyond it.
use lensweft_editor::{
    workflow::WorkflowDraft, Action, Bindings, EditorSession, Id, Input, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn execute(action: &str, pattern: &str, output: &str, commas: usize) -> RunReport {
    let bindings = Bindings {
        inputs: [
            ("text".into(), Input::Text(",".repeat(commas))),
            (pattern.into(), Input::Text(",".into())),
        ]
        .into(),
        outputs: [(output.into(), id("parts"))].into(),
    };
    let body = vec![Node::Action {
        id: id("step"),
        action: Action::catalog(action, 1, bindings).unwrap(),
    }];
    let parts = Variable {
        id: id("parts"),
        name: "parts".into(),
        ty: Scalar::List,
        scope: Scope::Output,
    };
    let doc = WorkflowDocument::with_variables(id("flow"), 1, body, vec![parts]).unwrap();
    let wire = WorkflowDraft::new("Flow", EditorSession::new(doc))
        .to_bytes()
        .unwrap();
    run(Request {
        workflow: &wire,
        workflow_id: &id("flow"),
        revision: 1,
        revision_hash: Sha256::digest(&wire).into(),
        generation: 1,
        inputs: &HashMap::new(),
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}

#[test]
fn split_over_the_part_limit_reports_limit_like_regex() {
    // 255 commas split into 256 parts; 256 commas are 256 matches.
    for (action, pattern, output, fits) in [
        ("text.split", "delimiter", "parts", 255),
        ("text.regex", "pattern", "matches", 256),
    ] {
        let report = execute(action, pattern, output, fits);
        assert_eq!(report.terminal, Terminal::Succeeded, "{action}");
        assert!(
            matches!(report.outputs.as_slice(), [(_, Value::ListText(parts))] if parts.len() == 256),
            "{action}"
        );
        for over in [fits + 1, 257] {
            let report = execute(action, pattern, output, over);
            assert_eq!(
                report.terminal,
                Terminal::Failed(Failure::Limit),
                "{action}"
            );
            assert!(report.outputs.is_empty(), "{action}");
        }
    }
}
