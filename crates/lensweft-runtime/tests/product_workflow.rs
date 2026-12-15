//! Cross the real editor, local draft file, preflight and host execution boundaries.
//! No live Studio run, native UI, external Log or file-action authorization.
use lensweft_editor::{
    workflow::{open, OpenedWorkflow, WorkflowDraft, WorkflowError},
    Action, Binding, Bindings, Branch, BranchStep, Command, EditError, EditorSession, Id, Input,
    Node, Scalar, Scope, TextField, Variable, WorkflowDocument,
};
use lensweft_runtime::{
    portable_text::{execute, Error, Request},
    simulation::{Diagnostic, Location, Outcome, Plan, Problem, Status},
    Bound,
};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::Path, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn reopen(path: &Path) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = open(path).unwrap() else {
        panic!("supported fixture unexpectedly opened read-only");
    };
    draft
}

fn replace(source: &str, find: &str, dest: &str) -> Action {
    Action::catalog(
        "text.replace",
        1,
        Bindings {
            inputs: [("text", source), ("from", find), ("to", "")]
                .map(|(key, value)| (key.into(), Input::Text(value.into())))
                .into(),
            outputs: [("text".into(), id(dest))].into(),
        },
    )
    .unwrap()
}

fn run_text(bytes: &[u8], pinned: [u8; 32]) -> Result<Bound<String>, Error> {
    let mut slot = None;
    let result = execute(
        Request {
            workflow: bytes,
            revision_hash: pinned,
            inputs: &HashMap::new(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        &mut slot,
    );
    assert_eq!(result.is_ok(), slot.is_some());
    result.map(|()| slot.unwrap())
}

#[test]
fn repair_legacy_label_then_execute_only_the_saved_revision_in_the_portable_host() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("labels.lwflow");
    // Model a repairable legacy v1 draft, not a new insertion with invalid fields.
    let document = WorkflowDocument::with_variables(
        id("labels"),
        7,
        vec![Node::Action {
            id: id("normalize"),
            action: replace("", "", "scratch"),
        }],
        [("scratch", Scope::Local), ("label", Scope::Output)]
            .map(|(name, scope)| Variable {
                id: id(name),
                name: name.into(),
                ty: Scalar::Text,
                scope,
            })
            .into(),
    )
    .unwrap();
    WorkflowDraft::new("Repair labels", EditorSession::new(document))
        .save_as(&path)
        .unwrap();
    let mut draft = reopen(&path);
    let mut stale = reopen(&path);
    let original = fs::read(&path).unwrap();
    let old_pin = Sha256::digest(&original).into();
    let problems =
        |draft: &WorkflowDraft| Plan::diagnose(draft.editor().document(), &[]).unwrap_err();
    let unsupported = || Problem::Unsupported(id("normalize"), "text.replace");
    let main = |problem| Diagnostic {
        problem,
        location: Location::Main,
    };
    assert_eq!(
        problems(&draft),
        [
            main(Problem::BlankInput(id("normalize"), TextField::Source)),
            main(Problem::BlankInput(id("normalize"), TextField::Find)),
            main(unsupported()),
        ]
    );
    assert!(matches!(
        run_text(&original, old_pin),
        Err(Error::EmptyPattern)
    ));

    let apply = |revision, find| {
        let Action::Catalog(action) = replace("Đơn-07-A", find, "label") else {
            panic!()
        };
        Command::SetBinding {
            workflow: id("labels"),
            revision,
            node_id: id("normalize"),
            binding: Binding::Catalog(action),
        }
    };
    assert_eq!(draft.dispatch(apply(7, "")), Err(EditError::InvalidBinding));
    assert_eq!(draft.to_bytes().unwrap(), original);
    draft.dispatch(apply(7, "-")).unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(
        draft.editor().document().body(),
        stale.editor().document().body()
    );
    assert!(matches!(
        draft.dispatch(apply(7, "-")),
        Err(EditError::StaleRevision { .. })
    ));
    draft.dispatch(apply(9, "-")).unwrap();
    let pin = Sha256::digest(draft.to_bytes().unwrap()).into();
    assert_eq!(fs::read(&path).unwrap(), original);
    draft.save().unwrap();
    assert!(matches!(stale.save(), Err(WorkflowError::ExternalChange)));

    let reopened = reopen(&path);
    assert_eq!(reopened.editor().document().revision(), 10);
    assert!(!reopened.editor().can_undo());
    // Repair does not mean F5 can run a Text action.
    assert_eq!(problems(&reopened), [main(unsupported())]);
    let saved = fs::read(&path).unwrap();
    assert_eq!(saved, reopened.to_bytes().unwrap());
    assert!(matches!(
        run_text(&saved, old_pin),
        Err(Error::StaleRevision)
    ));
    let result = run_text(&saved, pin).unwrap();
    assert_eq!(result.node_id, id("normalize"));
    assert_eq!(result.destination, id("label"));
    assert_eq!(result.value, "Đơn07A");
    assert_eq!(fs::read(&path).unwrap(), saved);
}

#[test]
fn repair_an_inactive_log_save_and_simulate_the_newly_selected_branch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("review.lwflow");
    let log = |name, message: &str| Node::Action {
        id: id(name),
        action: Action::Log {
            message: message.into(),
        },
    };
    let document = WorkflowDocument::new(
        id("review"),
        1,
        vec![Node::If {
            id: id("accepted"),
            condition: true,
            then_body: vec![log("send", "Approved")],
            else_body: vec![log("hold", " ")],
        }],
    )
    .unwrap();
    let mut draft = WorkflowDraft::new("Order review", EditorSession::new(document));
    draft.save_as(&path).unwrap();
    let mut edit = reopen(&path);
    assert_eq!(
        Plan::diagnose(edit.editor().document(), &[]).unwrap_err(),
        [Diagnostic {
            problem: Problem::Blank(id("hold")),
            location: Location::Inactive(BranchStep {
                parent: id("accepted"),
                branch: Branch::Else
            }),
        }]
    );
    for (revision, name, binding) in [
        (
            1,
            "hold",
            Binding::LogMessage("Manual review required".into()),
        ),
        (2, "accepted", Binding::Condition(false)),
    ] {
        edit.dispatch(Command::SetBinding {
            workflow: id("review"),
            revision,
            node_id: id(name),
            binding,
        })
        .unwrap();
    }
    edit.save().unwrap();
    let input = fs::read(&path).unwrap();
    let reopened = reopen(&path);
    let plan = Plan::diagnose(reopened.editor().document(), &[]).unwrap();
    assert_eq!((plan.revision(), plan.count()), (3, 2));
    let mut simulation = plan.start(&StopSignal::default());
    assert_eq!(simulation.advance(), Status::Running);
    assert_eq!(simulation.advance(), Status::Complete);
    assert_eq!(simulation.results()[0].id, id("accepted"));
    assert_eq!(simulation.results()[0].outcome, Outcome::Branch(false));
    assert_eq!(simulation.results()[1].id, id("hold"));
    assert_eq!(simulation.results()[1].outcome, Outcome::Message(None));
    assert_eq!(fs::read(&path).unwrap(), input);
}
