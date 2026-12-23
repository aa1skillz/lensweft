//! Canonical Editor-to-Runtime V1 composition. No fixture files or effects.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditError, EditorSession, Id, Input, InsertionSlot, Scalar, Scope,
    Variable, WorkflowDocument,
};
use lensweft_runtime::runtime_v1::{run_observed, Phase, Request, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::mpsc::sync_channel, time::Duration};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn output(key: &str) -> Variable {
    Variable {
        id: id(key),
        // Deliberately ambiguous by display name. Only the stable ID binds.
        name: "Order label".into(),
        ty: Scalar::Text,
        scope: Scope::Output,
    }
}

fn insert(
    draft: &mut WorkflowDraft,
    node: &str,
    left: Option<&str>,
    action: Action,
) -> Result<(), EditError> {
    let document = draft.editor().document();
    let slot = InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: vec![],
        left: left.map(id),
        right: None,
    };
    draft.dispatch(Command::InsertAction {
        slot,
        node_id: id(node),
        action,
    })
}

#[test]
fn authored_trim_then_replace_runs_one_pinned_wire_without_changing_draft() {
    let workflow = id("order_labels");
    let document = WorkflowDocument::with_variables(
        workflow.clone(),
        7,
        Vec::new(),
        // Publication follows declaration order, not step-completion order.
        vec![output("normalized_label"), output("trimmed_label")],
    )
    .unwrap();
    let mut draft = WorkflowDraft::new("Order labels", EditorSession::new(document));

    let trim = Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text("  Đơn/2026/08\u{2003}".into()))].into(),
            outputs: [("text".into(), id("trimmed_label"))].into(),
        },
    )
    .unwrap();
    insert(&mut draft, "trim_order", None, trim).unwrap();
    assert_eq!(draft.editor().document().revision(), 8);
    assert_eq!(draft.editor().undo_depth(), 1);
    let trim_only_wire = draft.to_bytes().unwrap();
    let trim_history = draft.editor().history_state();

    let replace = Action::catalog(
        "text.replace",
        1,
        Bindings {
            inputs: [
                ("text".into(), Input::Variable(id("trimmed_label"))),
                ("from".into(), Input::Text("/".into())),
                ("to".into(), Input::Text("-".into())),
            ]
            .into(),
            outputs: [("text".into(), id("normalized_label"))].into(),
        },
    )
    .unwrap();
    if let Err(err) = insert(&mut draft, "replace_order", Some("trim_order"), replace) {
        // On stock, preserve the actual authoring rejection and its atomicity.
        // Do not substitute a workflow-input binding or hand-write the wire.
        assert_eq!(draft.to_bytes().unwrap(), trim_only_wire);
        assert_eq!(draft.editor().document().revision(), 8);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(draft.editor().history_state(), trim_history);
        panic!("Editor refused the prior-produced Text Output reference: {err:?}");
    }

    let revision = draft.editor().document().revision();
    let history = draft.editor().history_state();
    assert_eq!(revision, 9);
    assert_eq!(draft.editor().undo_depth(), 2);
    let wire = draft.to_bytes().unwrap();
    let pin = Sha256::digest(&wire).into();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("Editor-produced wire with the prior Output must reopen as editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(
        reopened.editor().document().body(),
        draft.editor().document().body()
    );
    assert_eq!(
        reopened.editor().document().variables(),
        draft.editor().document().variables()
    );
    assert!(!reopened.editor().can_undo());

    let stop = StopSignal::default();
    let control = stop.control();
    let generation = 41;
    let steps = [
        ("trim_order", Phase::Started),
        ("trim_order", Phase::Completed),
        ("replace_order", Phase::Started),
        ("replace_order", Phase::Completed),
    ];
    let (sender, receiver) = sync_channel(steps.len());
    let report = run_observed(
        Request {
            workflow: &wire,
            workflow_id: &workflow,
            revision,
            revision_hash: pin,
            generation,
            // No host can supply the value Trim must produce in this run.
            inputs: &HashMap::new(),
            control: &control,
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        &sender,
    );
    drop(sender);

    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.rejected_node, None);
    assert_eq!(report.workflow_id, workflow);
    assert_eq!((report.revision, report.generation), (revision, generation));
    assert_eq!(
        report
            .events
            .iter()
            .map(|event| (event.node.as_str(), event.phase))
            .collect::<Vec<_>>(),
        steps
    );
    let updates: Vec<_> = receiver.try_iter().collect();
    assert_eq!(updates.len(), steps.len());
    for (ordinal, (update, (node, phase))) in updates.iter().zip(steps).enumerate() {
        assert_eq!(update.ordinal, ordinal);
        assert_eq!(update.workflow_id, workflow);
        assert_eq!((update.revision, update.generation), (revision, generation));
        assert_eq!(
            (update.event.node.as_str(), update.event.phase),
            (node, phase)
        );
    }
    assert_eq!(
        report
            .outputs
            .iter()
            .map(|(destination, value)| match value {
                Value::Text(text) => (destination.as_str(), text.as_str()),
                Value::Boolean(_)
                | Value::Integer(_)
                | Value::Date(_)
                | Value::Json(_)
                | Value::ListText(_)
                | Value::FilePath(_)
                | Value::FolderPath(_)
                | Value::Record(_)
                | Value::Table(_) => {
                    panic!("expected only the two declared Text outputs")
                }
            })
            .collect::<Vec<_>>(),
        [
            ("normalized_label", "Đơn-2026-08"),
            ("trimmed_label", "Đơn/2026/08"),
        ]
    );
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().document().revision(), revision);
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_eq!(draft.editor().history_state(), history);
}
