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

#[test]
fn a_json_value_the_run_accepted_can_be_extracted_at_its_root() {
    let source = format!("[{}]", vec!["1e5"; 2047].join(","));
    assert!(source.len() <= JsonValue::MAX_BYTES);
    let body = |extract: bool| {
        let mut body = vec![node(
            "parse",
            "data.parse_json",
            1,
            &[("text", Input::Variable(id("source")))],
            ("value", "parsed"),
        )];
        if extract {
            body.push(node(
                "extract",
                "data.extract_json",
                2,
                &[("value", Input::Variable(id("parsed"))), ("path", text(""))],
                ("value", "whole"),
            ));
        }
        body
    };
    let vars = || {
        vec![
            var("source", Scalar::Text, Scope::Input),
            var("parsed", Scalar::Json, Scope::Local),
            var("whole", Scalar::Json, Scope::Output),
        ]
    };
    let host = || HashMap::from([(id("source"), Value::Text(source.clone()))]);
    assert_eq!(
        execute(body(false), vars(), host()).terminal,
        Terminal::Succeeded
    );
    assert_eq!(
        execute(body(true), vars(), host()).terminal,
        Terminal::Succeeded
    );
}

#[test]
fn optional_date_fields_the_editor_saves_do_not_make_a_supported_step_unrunnable() {
    let vars = || {
        vec![
            var("day", Scalar::Date, Scope::Output),
            var("label", Scalar::Text, Scope::Output),
        ]
    };
    let plain = [("text", text("2024-02-29")), ("format", text("yyyy-MM-dd"))];
    let parse = |inputs: &[(&str, Input)]| {
        execute(
            vec![node("a", "date.parse", 1, inputs, ("date", "day"))],
            vars(),
            HashMap::new(),
        )
        .terminal
    };
    assert_eq!(parse(&plain), Terminal::Succeeded);
    let mut zoned = plain.to_vec();
    zoned.push(("timezone", text("")));
    let format = |inputs: &[(&str, Input)]| {
        execute(
            vec![node("a", "date.format", 1, inputs, ("text", "label"))],
            vars(),
            HashMap::new(),
        )
        .terminal
    };
    let plain = [
        ("value", Input::Date(Date::from_wire("2024-02-29").unwrap())),
        ("format", text("yyyy-MM-dd")),
    ];
    assert_eq!(format(&plain), Terminal::Succeeded);
    let mut local = plain.to_vec();
    local.push(("locale", text("vi-VN")));
    assert_eq!(
        (parse(&zoned), format(&local)),
        (Terminal::Succeeded, Terminal::Succeeded)
    );
}

#[test]
fn a_set_text_literal_over_the_run_limit_is_refused_while_authoring() {
    // Compare, Case, Length, Join, List and Text-index literals are refused there.
    let long = "x".repeat(8193);
    let bindings = |value: Input| Bindings {
        inputs: [("value".into(), value)].into(),
        outputs: [("value".into(), id("out"))].into(),
    };
    let report = execute(
        vec![node(
            "a",
            "var.set",
            2,
            &[("value", text(&long))],
            ("value", "out"),
        )],
        vec![var("out", Scalar::Text, Scope::Output)],
        HashMap::new(),
    );
    assert_eq!(report.terminal, Terminal::Rejected(Failure::Limit));
    assert!(Action::catalog("var.set", 2, bindings(text(&long))).is_err());
}

#[test]
fn text_made_by_date_format_can_be_read_by_a_later_step() {
    // The Runtime runs both steps; List/Case/Join text outputs are readable the same way.
    let day = Input::Date(Date::from_wire("2024-02-29").unwrap());
    let body = vec![
        node(
            "a",
            "date.format",
            1,
            &[("value", day), ("format", text("yyyy-MM-dd"))],
            ("text", "label"),
        ),
        node(
            "b",
            "text.trim",
            1,
            &[("text", Input::Variable(id("label")))],
            ("text", "out"),
        ),
    ];
    let vars = vec![
        var("label", Scalar::Text, Scope::Local),
        var("out", Scalar::Text, Scope::Output),
    ];
    assert!(WorkflowDocument::with_variables(id("flow"), 1, body, vars).is_ok());
}

fn number_file(left: &str) -> Vec<u8> {
    let body = vec![node(
        "a",
        "number.add",
        1,
        &[
            ("left", Input::Integer(77001)),
            ("right", Input::Integer(1)),
        ],
        ("result", "out"),
    )];
    let doc = WorkflowDocument::with_variables(
        id("flow"),
        1,
        body,
        vec![var("out", Scalar::Integer, Scope::Output)],
    )
    .unwrap();
    let wire = WorkflowDraft::new("Flow", EditorSession::new(doc))
        .to_bytes()
        .unwrap();
    let wire = String::from_utf8(wire).unwrap();
    assert_eq!(wire.matches("77001").count(), 1);
    wire.replace("77001", left).into_bytes()
}

#[test]
fn an_integer_spelling_the_editor_cannot_keep_is_not_rewritten() {
    let wire = number_file("-0");
    match decode(&wire).unwrap() {
        OpenedWorkflow::Editable(draft) => assert_eq!(
            String::from_utf8(draft.to_bytes().unwrap()).unwrap(),
            String::from_utf8(wire).unwrap()
        ),
        OpenedWorkflow::ReadOnly(_) => {}
    }
}

#[test]
fn an_unrepresentable_integer_opens_read_only_instead_of_failing_to_open() {
    for left in ["9223372036854775808", "1.5"] {
        assert!(
            matches!(decode(&number_file(left)), Ok(OpenedWorkflow::ReadOnly(_))),
            "{left}"
        );
    }
}
