//! Genuine Editor-authored Split -> Join with run-local typed List<Text>.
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
fn append(d: &mut WorkflowDraft, node: &str, left: Option<&str>, action: Action) {
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("join-flow"),
            revision: d.editor().document().revision(),
            scope: vec![],
            left: left.map(id),
            right: None,
        },
        node_id: id(node),
        action,
    })
    .unwrap();
}
fn draft(source: &str, delimiter: &str, ref_delimiter: bool) -> WorkflowDraft {
    let mut d = WorkflowDraft::new(
        "Split Join",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("join-flow"),
                1,
                vec![],
                vec![
                    Variable {
                        id: id("parts"),
                        name: "Same caption".into(),
                        scope: Scope::Local,
                        ty: Scalar::List,
                    },
                    Variable {
                        id: id("delimiter"),
                        name: "Same caption".into(),
                        scope: Scope::Local,
                        ty: Scalar::Text,
                    },
                    Variable {
                        id: id("out"),
                        name: "Same caption".into(),
                        scope: Scope::Output,
                        ty: Scalar::Text,
                    },
                ],
            )
            .unwrap(),
        ),
    );
    append(
        &mut d,
        "split",
        None,
        Action::catalog(
            "text.split",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Text(source.into())),
                    ("delimiter".into(), Input::Text("::".into())),
                ]
                .into(),
                outputs: [("parts".into(), id("parts"))].into(),
            },
        )
        .unwrap(),
    );
    if ref_delimiter {
        append(
            &mut d,
            "trim",
            Some("split"),
            Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), Input::Text(format!("  {delimiter}  ")))].into(),
                    outputs: [("text".into(), id("delimiter"))].into(),
                },
            )
            .unwrap(),
        );
    }
    let delim = if ref_delimiter {
        Input::Variable(id("delimiter"))
    } else {
        Input::Text(delimiter.into())
    };
    append(
        &mut d,
        "join",
        Some(if ref_delimiter { "trim" } else { "split" }),
        Action::catalog(
            "text.join",
            1,
            Bindings {
                inputs: [
                    ("parts".into(), Input::Variable(id("parts"))),
                    ("delimiter".into(), delim),
                ]
                .into(),
                outputs: [("text".into(), id("out"))].into(),
            },
        )
        .unwrap(),
    );
    d
}
fn execute(
    d: &WorkflowDraft,
    inputs: &HashMap<Id, Value>,
) -> lensweft_runtime::runtime_v1::RunReport {
    let wire = d.to_bytes().unwrap();
    let control = StopSignal::default().control();
    run(Request {
        workflow: &wire,
        workflow_id: &id("join-flow"),
        revision: d.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 38,
        inputs,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}
#[test]
fn authored_split_join_uses_ordered_typed_parts_and_literal_or_prior_text_delimiter() {
    for (delimiter, ref_delimiter, expected) in
        [("::", true, "::Đơn::::2026::"), ("", false, "Đơn2026")]
    {
        let d = draft("::Đơn::::2026::", delimiter, ref_delimiter);
        let wire = d.to_bytes().unwrap();
        let history = d.editor().history_state();
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!()
        };
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        let report = execute(&reopened, &HashMap::new());
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert!(
            matches!(report.outputs.as_slice(),[(key,Value::Text(value))] if key==&id("out")&&value==expected)
        );
        assert_eq!(report.events.len(), if ref_delimiter { 6 } else { 4 });
        assert_eq!(d.to_bytes().unwrap(), wire);
        assert_eq!(d.editor().history_state(), history);
    }
}
#[test]
fn join_expansion_limit_and_forged_host_list_refuse_no_partial_output() {
    let d = draft("a::b", &"x".repeat(8192), false);
    let report = execute(&d, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Failed(Failure::Limit));
    assert!(report.outputs.is_empty());
    let d = draft("a::b", ",", false);
    let host = HashMap::from([(id("parts"), Value::ListText(vec!["forged".into()]))]);
    let report = execute(&d, &host);
    assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
    assert!(report.events.is_empty() && report.outputs.is_empty());
}
