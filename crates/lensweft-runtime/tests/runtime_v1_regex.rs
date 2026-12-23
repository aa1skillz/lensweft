//! Approved bounded whole-match Regex through actual authored workflow bytes.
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

fn variable(key: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(key),
        name: "Same caption".into(),
        ty,
        scope,
    }
}

fn draft() -> WorkflowDraft {
    let document = WorkflowDocument::with_variables(
        id("regex_flow"),
        1,
        vec![],
        vec![
            variable("source", Scalar::Text, Scope::Input),
            variable("pattern", Scalar::Text, Scope::Input),
            variable("clean_source", Scalar::Text, Scope::Local),
            variable("clean_pattern", Scalar::Text, Scope::Output),
            variable("matches", Scalar::List, Scope::Output),
        ],
    )
    .unwrap();
    WorkflowDraft::new("Regex workflow", EditorSession::new(document))
}

fn literal(value: &str) -> Input {
    Input::Text(value.into())
}

fn insert(d: &mut WorkflowDraft, node: &str, left: Option<&str>, action: Action) {
    let doc = d.editor().document();
    let slot = InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: left.map(id),
        right: None,
    };
    d.dispatch(Command::InsertAction {
        slot,
        node_id: id(node),
        action,
    })
    .unwrap();
}

fn trim(text: &str, output: &str) -> Action {
    Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), literal(text))].into(),
            outputs: [("text".into(), id(output))].into(),
        },
    )
    .unwrap()
}

fn extract(text: Input, pattern: Input) -> Action {
    Action::catalog(
        "text.regex",
        1,
        Bindings {
            inputs: [("text".into(), text), ("pattern".into(), pattern)].into(),
            outputs: [("matches".into(), id("matches"))].into(),
        },
    )
    .unwrap()
}

fn execute(
    draft: &WorkflowDraft,
    inputs: &HashMap<Id, Value>,
) -> lensweft_runtime::runtime_v1::RunReport {
    let wire = draft.to_bytes().unwrap();
    let control = StopSignal::default().control();
    run(Request {
        workflow: &wire,
        workflow_id: draft.editor().document().id(),
        revision: draft.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 8,
        inputs,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}

#[test]
fn authored_regex_from_two_real_prior_text_results_is_ordered_and_lossless() {
    let mut d = draft();
    insert(
        &mut d,
        "source_trim",
        None,
        trim("  A:07 B:20  ", "clean_source"),
    );
    insert(
        &mut d,
        "pattern_trim",
        Some("source_trim"),
        trim(r"  ([A-Z]):([0-9]+)  ", "clean_pattern"),
    );
    insert(
        &mut d,
        "extract",
        Some("pattern_trim"),
        extract(
            Input::Variable(id("clean_source")),
            Input::Variable(id("clean_pattern")),
        ),
    );
    let bytes = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("exact Regex must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    let report = execute(&reopened, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(matches!(&report.outputs[..],
        [(pattern, Value::Text(opaque)), (matches, Value::ListText(parts))]
        if pattern == &id("clean_pattern") && opaque == r"([A-Z]):([0-9]+)"
        && matches == &id("matches") && parts == &["A:07", "B:20"]));
    assert_eq!(d.to_bytes().unwrap(), bytes);
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(d.editor().undo_depth(), 3);
}

#[test]
fn authored_opaque_regex_stays_lossless_but_invalid_or_bounded_execution_refuses_atomically() {
    for (source, pattern, failure) in [
        ("abc".to_owned(), "[".to_owned(), Failure::InvalidBinding),
        ("x".repeat(257), "x".to_owned(), Failure::Limit),
        ("x".to_owned(), "x".repeat(1025), Failure::Limit),
    ] {
        let mut d = draft();
        insert(
            &mut d,
            "extract",
            None,
            extract(
                Input::Variable(id("source")),
                Input::Variable(id("pattern")),
            ),
        );
        let bytes = d.to_bytes().unwrap();
        let history = d.editor().history_state();
        let report = execute(
            &d,
            &HashMap::from([
                (id("source"), Value::Text(source)),
                (id("pattern"), Value::Text(pattern)),
            ]),
        );
        assert_eq!(report.terminal, Terminal::Failed(failure));
        assert!(report.outputs.is_empty());
        assert_eq!(d.to_bytes().unwrap(), bytes);
        assert_eq!(d.editor().history_state(), history);
    }
    let mut d = draft();
    insert(
        &mut d,
        "extract",
        None,
        extract(literal("abc"), literal("[")),
    );
    let bytes = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("historically opaque invalid pattern must stay editable")
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert_eq!(
        execute(&reopened, &HashMap::new()).terminal,
        Terminal::Failed(Failure::InvalidBinding)
    );
}
