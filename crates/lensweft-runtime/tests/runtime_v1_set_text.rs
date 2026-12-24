//! Exact V31 authored Text literal Set→Trim→Replace; no external effects.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Node, Scalar, Scope,
    Variable, WorkflowDocument, SET_VARIABLE_ID, SET_VARIABLE_TEXT_MAX_BYTES,
};
use lensweft_runtime::runtime_v1::{run, run_observed, Failure, Phase, Request, Terminal, Value};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::mpsc::sync_channel, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn var(s: &str, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: "Same caption".into(),
        ty: Scalar::Text,
        scope,
    }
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
fn set(value: &str, out: &str) -> Action {
    Action::catalog(
        SET_VARIABLE_ID,
        1,
        Bindings {
            inputs: [("value".into(), Input::Text(value.into()))].into(),
            outputs: [("value".into(), id(out))].into(),
        },
    )
    .unwrap()
}

#[test]
fn authored_set_text_produces_exact_local_consumed_by_trim_and_replace() {
    let workflow = id("set_text_chain");
    let doc = WorkflowDocument::with_variables(
        workflow.clone(),
        10,
        vec![],
        vec![
            var("final", Scope::Output),
            var("seed", Scope::Local),
            var("trimmed", Scope::Output),
        ],
    )
    .unwrap();
    let mut d = WorkflowDraft::new("Typed in-memory chain", EditorSession::new(doc));
    insert(&mut d, "set", None, set("  Đơn/2026/08\u{2003}", "seed"));
    insert(
        &mut d,
        "trim",
        Some("set"),
        Action::catalog(
            "text.trim",
            1,
            Bindings {
                inputs: [("text".into(), Input::Variable(id("seed")))].into(),
                outputs: [("text".into(), id("trimmed"))].into(),
            },
        )
        .unwrap(),
    );
    insert(
        &mut d,
        "replace",
        Some("trim"),
        Action::catalog(
            "text.replace",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Variable(id("trimmed"))),
                    ("from".into(), Input::Text("/".into())),
                    ("to".into(), Input::Text("-".into())),
                ]
                .into(),
                outputs: [("text".into(), id("final"))].into(),
            },
        )
        .unwrap(),
    );
    let wire = d.to_bytes().unwrap();
    let revision = d.editor().document().revision();
    let history = d.editor().history_state();
    assert_eq!(d.editor().undo_depth(), 3);
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("real Editor wire must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let ctrl = StopSignal::default().control();
    let (sink, receiver) = sync_channel(6);
    let report = run_observed(
        Request {
            workflow: &wire,
            workflow_id: &workflow,
            revision,
            revision_hash: Sha256::digest(&wire).into(),
            generation: 21,
            inputs: &HashMap::new(),
            control: &ctrl,
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        &sink,
    );
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.outputs.len(), 2);
    assert_eq!(report.outputs[0].0, id("final"));
    assert!(matches!(&report.outputs[0].1, Value::Text(s) if s=="Đơn-2026-08"));
    assert_eq!(report.outputs[1].0, id("trimmed"));
    assert!(matches!(&report.outputs[1].1, Value::Text(s) if s=="Đơn/2026/08"));
    for (n, (expected, phase)) in [
        ("set", Phase::Started),
        ("set", Phase::Completed),
        ("trim", Phase::Started),
        ("trim", Phase::Completed),
        ("replace", Phase::Started),
        ("replace", Phase::Completed),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(report.events[n].node, id(expected));
        assert_eq!(report.events[n].phase, phase);
        let observed = receiver.try_recv().unwrap();
        assert_eq!(observed.ordinal, n);
        assert_eq!(observed.event.node, id(expected));
        assert_eq!(observed.event.phase, phase);
    }
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(d.editor().undo_depth(), 3);
}

#[test]
fn literal_set_exports_even_empty_and_preflight_failure_in_untaken_arm_exports_nothing() {
    let workflow = id("set_empty");
    let doc = WorkflowDocument::with_variables(
        workflow.clone(),
        1,
        vec![],
        vec![var("result", Scope::Output)],
    )
    .unwrap();
    let mut d = WorkflowDraft::new("Empty literal output", EditorSession::new(doc));
    insert(&mut d, "set", None, set("", "result"));
    let execute = |d: &WorkflowDraft| {
        let wire = d.to_bytes().unwrap();
        let control = StopSignal::default().control();
        let (sink, _rx) = sync_channel(4);
        run_observed(
            Request {
                workflow: &wire,
                workflow_id: &workflow,
                revision: d.editor().document().revision(),
                revision_hash: Sha256::digest(&wire).into(),
                generation: 1,
                inputs: &HashMap::new(),
                control: &control,
                deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
            },
            &sink,
        )
    };
    let ok = execute(&d);
    assert_eq!(ok.terminal, Terminal::Succeeded);
    assert!(
        matches!(&ok.outputs[..], [(out,Value::Text(value))] if out==&id("result") && value.is_empty())
    );
    d.dispatch(Command::InsertIf {
        slot: InsertionSlot {
            workflow: workflow.clone(),
            revision: d.editor().document().revision(),
            scope: vec![],
            left: Some(id("set")),
            right: None,
        },
        node_id: id("if"),
        condition: true,
    })
    .unwrap();
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: workflow.clone(),
            revision: d.editor().document().revision(),
            scope: vec![lensweft_editor::BranchStep {
                parent: id("if"),
                branch: lensweft_editor::Branch::Else,
            }],
            left: None,
            right: None,
        },
        node_id: id("unlisted"),
        action: Action::catalog(
            "system.notify",
            1,
            Bindings {
                inputs: [
                    ("title".into(), Input::Text("Notice".into())),
                    ("message".into(), Input::Text("inert".into())),
                ]
                .into(),
                ..Bindings::default()
            },
        )
        .unwrap(),
    })
    .unwrap();
    let before = d.to_bytes().unwrap();
    let refused = execute(&d);
    assert_eq!(
        refused.terminal,
        Terminal::Rejected(Failure::UnsupportedAction)
    );
    assert!(refused.events.is_empty() && refused.outputs.is_empty());
    assert_eq!(d.to_bytes().unwrap(), before);
}

#[test]
fn the_authoring_limit_of_set_v2_is_the_run_limit() {
    let saved = |length: usize| {
        let action = Action::catalog(
            SET_VARIABLE_ID,
            2,
            Bindings {
                inputs: [("value".into(), Input::Text("@text@".into()))].into(),
                outputs: [("value".into(), id("final"))].into(),
            },
        )
        .unwrap();
        let body = vec![Node::Action {
            id: id("set"),
            action,
        }];
        let doc = WorkflowDocument::with_variables(
            id("flow"),
            1,
            body,
            vec![var("final", Scope::Output)],
        )
        .unwrap();
        let wire = WorkflowDraft::new("Flow", EditorSession::new(doc))
            .to_bytes()
            .unwrap();
        // A file from before the authoring limit, not something the Editor now makes.
        String::from_utf8(wire)
            .unwrap()
            .replace("@text@", &"x".repeat(length))
            .into_bytes()
    };
    let execute = |wire: &[u8]| {
        let OpenedWorkflow::Editable(draft) = decode(wire).unwrap() else {
            panic!("a stored long text must stay editable")
        };
        assert_eq!(draft.to_bytes().unwrap(), wire);
        run(Request {
            workflow: wire,
            workflow_id: &id("flow"),
            revision: 1,
            revision_hash: Sha256::digest(wire).into(),
            generation: 1,
            inputs: &HashMap::new(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        })
    };
    let fits = execute(&saved(SET_VARIABLE_TEXT_MAX_BYTES));
    assert_eq!(fits.terminal, Terminal::Succeeded);
    let over = execute(&saved(SET_VARIABLE_TEXT_MAX_BYTES + 1));
    assert_eq!(over.terminal, Terminal::Rejected(Failure::Limit));
    assert_eq!(over.rejected_node, Some(id("set")));
    assert!(over.events.is_empty() && over.outputs.is_empty());
}
