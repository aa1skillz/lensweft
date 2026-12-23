//! Actual Editor-authored prior-produced Text bindings into structured outputs.
use lensweft_editor::{
    workflow::{decode, JsonValue, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Phase, Request, Terminal, Value};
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

fn append(draft: &mut WorkflowDraft, node: &str, left: Option<&str>, action: Action) {
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("flow"),
                revision: draft.editor().document().revision(),
                scope: vec![],
                left: left.map(id),
                right: None,
            },
            node_id: id(node),
            action,
        })
        .unwrap();
}

fn transform(name: &str, inputs: &[(&str, Input)], output: &str, destination: &str) -> Action {
    Action::catalog(
        name,
        1,
        Bindings {
            inputs: inputs
                .iter()
                .map(|(key, value)| ((*key).into(), value.clone()))
                .collect(),
            outputs: [(output.into(), id(destination))].into(),
        },
    )
    .unwrap()
}

#[test]
fn authored_trim_to_parse_and_trim_to_split_with_typed_prior_outputs() {
    let mut draft = WorkflowDraft::new(
        "Structured prior Text",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                1,
                vec![],
                vec![
                    variable("json_source", Scalar::Text, Scope::Local),
                    variable("parts_source", Scalar::Text, Scope::Local),
                    variable("separator", Scalar::Text, Scope::Local),
                    variable("parsed", Scalar::Json, Scope::Output),
                    variable("parts", Scalar::List, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    );
    let text = r#"{"Đơn":900719925474099312345,"items":[true,null]}"#;
    append(
        &mut draft,
        "trim_json",
        None,
        transform(
            "text.trim",
            &[("text", Input::Text(format!("  {text}\u{2003}")))],
            "text",
            "json_source",
        ),
    );
    append(
        &mut draft,
        "parse",
        Some("trim_json"),
        transform(
            "data.parse_json",
            &[("text", Input::Variable(id("json_source")))],
            "value",
            "parsed",
        ),
    );
    append(
        &mut draft,
        "trim_parts",
        Some("parse"),
        transform(
            "text.trim",
            &[("text", Input::Text(" :: A::Đơn:::: ".into()))],
            "text",
            "parts_source",
        ),
    );
    append(
        &mut draft,
        "trim_delimiter",
        Some("trim_parts"),
        transform(
            "text.trim",
            &[("text", Input::Text(" :: ".into()))],
            "text",
            "separator",
        ),
    );
    append(
        &mut draft,
        "split",
        Some("trim_delimiter"),
        transform(
            "text.split",
            &[
                ("text", Input::Variable(id("parts_source"))),
                ("delimiter", Input::Variable(id("separator"))),
            ],
            "parts",
            "parts",
        ),
    );
    let wire = draft.to_bytes().unwrap();
    let revision = draft.editor().document().revision();
    let history = draft.editor().history_state();
    assert_eq!(draft.editor().undo_depth(), 5);
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("prior structured workflow must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let control = StopSignal::default().control();
    let report = run(Request {
        workflow: &wire,
        workflow_id: &id("flow"),
        revision,
        revision_hash: Sha256::digest(&wire).into(),
        generation: 31,
        inputs: &HashMap::new(),
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    });
    assert_eq!(report.terminal, Terminal::Succeeded);
    let [(json_id, Value::Json(json)), (list_id, Value::ListText(parts))] =
        report.outputs.as_slice()
    else {
        panic!("expected both typed outputs")
    };
    assert_eq!(json_id, &id("parsed"));
    assert_eq!(json.as_value(), JsonValue::parse(text).unwrap().as_value());
    assert_eq!(list_id, &id("parts"));
    assert_eq!(parts, &vec!["", " A", "Đơn", "", ""]);
    assert_eq!(
        report
            .events
            .iter()
            .map(|event| (event.node.as_str(), event.phase))
            .collect::<Vec<_>>(),
        [
            "trim_json",
            "parse",
            "trim_parts",
            "trim_delimiter",
            "split"
        ]
        .into_iter()
        .flat_map(|node| [(node, Phase::Started), (node, Phase::Completed)])
        .collect::<Vec<_>>()
    );
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 5);
}
