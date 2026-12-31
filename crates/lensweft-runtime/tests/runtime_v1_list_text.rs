//! Exact V37 authored prior List<Text> graph, no host List ingress.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run, Failure, Request, RunReport, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn variable(name: &str, scope: Scope, ty: Scalar) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    }
}
fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Prior List",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                1,
                vec![],
                vec![
                    variable("parts", Scope::Local, Scalar::List),
                    variable("unused", Scope::Local, Scalar::List),
                    variable("sliced", Scope::Local, Scalar::List),
                    variable("reversed", Scope::Output, Scalar::List),
                    variable("length", Scope::Output, Scalar::Integer),
                    variable("text", Scope::Output, Scalar::Text),
                    variable("contains", Scope::Output, Scalar::Boolean),
                    variable("joined", Scope::Output, Scalar::Text),
                    variable("index", Scope::Input, Scalar::Integer),
                ],
            )
            .unwrap(),
        ),
    )
}
fn slot(d: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    let doc = d.editor().document();
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: left.map(id),
        right: right.map(id),
    }
}
fn insert(
    d: &mut WorkflowDraft,
    left: Option<&str>,
    right: Option<&str>,
    name: &str,
    action: Action,
) -> Result<(), EditError> {
    d.dispatch(Command::InsertAction {
        slot: slot(d, left, right),
        node_id: id(name),
        action,
    })
}
fn split(value: &str, out: &str) -> Action {
    Action::catalog(
        "text.split",
        1,
        Bindings {
            inputs: [
                ("text".into(), Input::Text(value.into())),
                ("delimiter".into(), Input::Text("|".into())),
            ]
            .into(),
            outputs: [("parts".into(), id(out))].into(),
        },
    )
    .unwrap()
}
fn list(
    action: &str,
    source: &str,
    extra: Vec<(&str, Input)>,
    output: &str,
    out: &str,
) -> Result<Action, EditError> {
    Action::catalog(
        action,
        1,
        Bindings {
            inputs: std::iter::once(("parts".into(), Input::Variable(id(source))))
                .chain(extra.into_iter().map(|(key, val)| (key.into(), val)))
                .collect(),
            outputs: [(output.into(), id(out))].into(),
        },
    )
}
fn run_draft(d: &WorkflowDraft, inputs: &HashMap<Id, Value>) -> RunReport {
    let wire = d.to_bytes().unwrap();
    let control = StopSignal::default().control();
    run(Request {
        workflow: &wire,
        workflow_id: d.editor().document().id(),
        revision: d.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 9,
        inputs,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
    })
}

#[test]
fn authored_split_five_list_consumers_and_join_run_one_exact_workflow() {
    let mut d = draft();
    insert(&mut d, None, None, "split", split("Đơn||B|", "parts")).unwrap();
    insert(
        &mut d,
        Some("split"),
        None,
        "length_node",
        list("list.length", "parts", vec![], "length", "length").unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        Some("length_node"),
        None,
        "get_node",
        list(
            "list.get",
            "parts",
            vec![("index", Input::Variable(id("index")))],
            "text",
            "text",
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        Some("get_node"),
        None,
        "contains_node",
        list(
            "list.contains",
            "parts",
            vec![("text", Input::Variable(id("text")))],
            "result",
            "contains",
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        Some("contains_node"),
        None,
        "slice_node",
        list(
            "list.slice",
            "parts",
            vec![
                ("start", Input::Integer(0)),
                ("count", Input::Variable(id("length"))),
            ],
            "parts",
            "sliced",
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        Some("slice_node"),
        None,
        "reverse_node",
        list("list.reverse", "sliced", vec![], "parts", "reversed").unwrap(),
    )
    .unwrap();
    let join = Action::catalog(
        "text.join",
        1,
        Bindings {
            inputs: [
                ("parts".into(), Input::Variable(id("reversed"))),
                ("delimiter".into(), Input::Text("|".into())),
            ]
            .into(),
            outputs: [("text".into(), id("joined"))].into(),
        },
    )
    .unwrap();
    insert(&mut d, Some("reverse_node"), None, "join", join).unwrap();
    let wire = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let OpenedWorkflow::Editable(mut reopened) = decode(&wire).unwrap() else {
        panic!("closed profiles reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let report = run_draft(
        &reopened,
        &HashMap::from([(id("index"), Value::Integer(1))]),
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(
        matches!(&report.outputs[..],[(rev,Value::ListText(parts)),(len,Value::Integer(4)),(text,Value::Text(s)),(contains,Value::Boolean(true)),(joined,Value::Text(j))]
        if rev==&id("reversed") && parts==&["","B","","Đơn"] && len==&id("length") && text==&id("text") && s.is_empty() && contains==&id("contains") && joined==&id("joined") && j=="|B||Đơn")
    );
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().history_state(), history);
    let report = run_draft(
        &reopened,
        &HashMap::from([(id("index"), Value::Integer(4))]),
    );
    assert_eq!(report.terminal, Terminal::Failed(Failure::InvalidBinding));
    assert!(report.outputs.is_empty());
    let edit = Command::SetBinding {
        workflow: id("flow"),
        revision: reopened.editor().document().revision(),
        node_id: id("get_node"),
        binding: Binding::Field {
            action: "list.get".into(),
            version: 1,
            change: Change::Input {
                key: "index".into(),
                value: Some(Input::Integer(2)),
            },
        },
    };
    reopened.dispatch(edit).unwrap();
    let report = run_draft(&reopened, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(report
        .outputs
        .iter()
        .any(|(key, value)| key == &id("text") && matches!(value,Value::Text(s) if s=="B")));
    reopened.dispatch(Command::Undo).unwrap();
    let mut a: serde_json::Value = serde_json::from_slice(&wire).unwrap();
    let mut b: serde_json::Value = serde_json::from_slice(&reopened.to_bytes().unwrap()).unwrap();
    a.as_object_mut().unwrap().remove("revision");
    b.as_object_mut().unwrap().remove("revision");
    assert_eq!(a, b);
}

#[test]
fn list_profiles_reject_forward_alias_wrong_literals_and_host_list_injection_atomically() {
    let mut d = draft();
    let before = d.to_bytes().unwrap();
    assert!(insert(
        &mut d,
        None,
        None,
        "forward",
        list("list.length", "parts", vec![], "length", "length").unwrap()
    )
    .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    assert!(list("list.reverse", "parts", vec![], "parts", "parts").is_err());
    assert!(list(
        "list.get",
        "parts",
        vec![("index", Input::Integer(-1))],
        "text",
        "text"
    )
    .is_err());
    assert!(list(
        "list.get",
        "parts",
        vec![("index", Input::Integer(256))],
        "text",
        "text"
    )
    .is_err());
    assert!(list(
        "list.slice",
        "parts",
        vec![("start", Input::Integer(256)), ("count", Input::Integer(1))],
        "parts",
        "sliced"
    )
    .is_err());
    assert!(list(
        "list.get",
        "parts",
        vec![("index", Input::Boolean(true))],
        "text",
        "text"
    )
    .is_err());
    insert(&mut d, None, None, "split", split("a|b", "parts")).unwrap();
    let before = d.to_bytes().unwrap();
    assert!(insert(
        &mut d,
        Some("split"),
        None,
        "unproduced",
        list("list.reverse", "unused", vec![], "parts", "sliced").unwrap()
    )
    .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
    insert(
        &mut d,
        Some("split"),
        None,
        "slice",
        list(
            "list.slice",
            "parts",
            vec![("start", Input::Integer(2)), ("count", Input::Integer(0))],
            "parts",
            "sliced",
        )
        .unwrap(),
    )
    .unwrap();
    insert(
        &mut d,
        Some("slice"),
        None,
        "reverse",
        list("list.reverse", "sliced", vec![], "parts", "reversed").unwrap(),
    )
    .unwrap();
    let report = run_draft(&d, &HashMap::new());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert!(
        matches!(&report.outputs[..],[(key,Value::ListText(parts))] if key==&id("reversed") && parts.is_empty())
    );
    let report = run_draft(
        &d,
        &HashMap::from([(id("parts"), Value::ListText(vec!["fake".into()]))]),
    );
    assert!(matches!(report.terminal, Terminal::Rejected(_)));
    assert!(report.outputs.is_empty());
    let before = d.to_bytes().unwrap();
    assert!(d
        .dispatch(Command::DeleteAction {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            scope: vec![],
            node_id: id("split")
        })
        .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
}

#[test]
fn prior_list_picker_and_lifecycle_refuse_non_text_list_producer() {
    use lensweft_editor::{list_text::ListTextOperation, PriorTextTarget};
    let mut d = draft();
    insert(&mut d, None, None, "split", split("a|b", "parts")).unwrap();
    let fields = ListTextOperation::Length.fields().unwrap();
    let parts_field = &fields[0];
    let at = slot(&d, Some("split"), None);
    let chosen = d
        .editor()
        .prior_produced_structured_sources(
            PriorTextTarget::Insert(&at),
            "list.length",
            1,
            parts_field,
            Some(&id("length")),
        )
        .unwrap();
    assert_eq!(chosen, vec![&id("parts")]);
    let start = Action::catalog(
        "excel.create",
        1,
        Bindings {
            inputs: Default::default(),
            outputs: [("session".into(), id("book"))].into(),
        },
    )
    .unwrap();
    d.dispatch(Command::InsertActionWithLocals {
        slot: at,
        node_id: id("book_start"),
        action: start,
        variables: vec![variable("book", Scope::Local, Scalar::ExcelSession)],
    })
    .unwrap();
    let use_book = Action::catalog(
        "excel.list_sheets",
        1,
        Bindings {
            inputs: [("session".into(), Input::Variable(id("book")))].into(),
            outputs: [("sheets".into(), id("parts"))].into(),
        },
    )
    .unwrap();
    insert(&mut d, Some("book_start"), None, "sheets", use_book).unwrap();
    let before = d.to_bytes().unwrap();
    let at = slot(&d, Some("sheets"), None);
    assert!(d
        .editor()
        .prior_produced_structured_sources(
            PriorTextTarget::Insert(&at),
            "list.length",
            1,
            parts_field,
            Some(&id("length"))
        )
        .unwrap()
        .is_empty());
    assert!(insert(
        &mut d,
        Some("sheets"),
        None,
        "wrong",
        list("list.length", "parts", vec![], "length", "length").unwrap()
    )
    .is_err());
    assert_eq!(d.to_bytes().unwrap(), before);
}
