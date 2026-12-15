use super::*;
use crate::studio::portable_draft::{PreviewError, test_literal_draft};
use lensweft_editor::{
    Action, Binding, Change, Command, EditError, Input, InsertionSlot, workflow::open,
};
use lensweft_runtime::simulation::{Outcome, Plan, Problem, Status};
use lensweft_wait::StopSignal;

fn first_change(example: Example, doc: &WorkflowDocument) -> Command {
    let workflow = doc.id().clone();
    let revision = doc.revision();
    let (node, binding) = match example {
        Example::Blank => {
            return Command::InsertAction {
                slot: InsertionSlot {
                    workflow,
                    revision,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: Id::new("request").unwrap(),
                action: Action::Log {
                    message: "Request received".into(),
                },
            };
        }
        Example::Review => ("has_attachment", Binding::Condition(true)),
        Example::OrderCode => ("remove_separators", replace("to", "/")),
        Example::Trace => ("review", Binding::Condition(false)),
    };
    Command::SetBinding {
        workflow,
        revision,
        node_id: Id::new(node).unwrap(),
        binding,
    }
}

fn replace(key: &str, literal: &str) -> Binding {
    Binding::Field {
        action: "text.replace".into(),
        version: 1,
        change: Change::Input {
            key: key.into(),
            value: Some(Input::Text(literal.into())),
        },
    }
}

#[test]
fn each_start_is_a_fresh_editable_copy_with_a_real_save_and_undo_boundary() {
    let dir = tempfile::tempdir().unwrap();
    for example in std::iter::once(Example::Blank).chain(Example::ALL.iter().copied()) {
        let mut draft = example.draft().unwrap();
        let before = draft.editor().document().clone();
        assert!(draft.path().is_none() && !draft.editor().can_undo());
        assert!(matches!(draft.save(), Err(WorkflowError::NeedsPath)));
        draft.dispatch(first_change(example, &before)).unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let path = dir.path().join(format!("{}.lwflow", before.id().as_str()));
        draft.save_as(&path).unwrap();
        let saved = draft.to_bytes().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        let OpenedWorkflow::Editable(mut reopened) = open(&path).unwrap() else {
            panic!("saved template became read-only");
        };
        assert_eq!(reopened.editor().document(), draft.editor().document());
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        assert_eq!(
            reopened.dispatch(Command::Undo),
            Err(EditError::NothingToUndo)
        );
        draft.dispatch(Command::Undo).unwrap();
        let undone = draft.editor().document();
        assert_eq!(undone.revision(), before.revision() + 2);
        assert_eq!(undone.body(), before.body());
        assert_eq!(undone.variables(), before.variables());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        let mut fresh = example.draft().unwrap();
        assert_eq!(fresh.editor().document(), &before);
        assert!(matches!(
            fresh.save_as(&path),
            Err(WorkflowError::DestinationExists)
        ));
        assert!(fresh.path().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
    }
}

#[test]
fn checklist_simulates_both_choices_without_publishing_log_text() {
    let mut draft = Example::Review.draft().unwrap();
    let check = |draft: &WorkflowDraft, condition, selected| {
        let plan = Plan::diagnose(draft.editor().document(), &[]).unwrap();
        let mut test = plan.start(&StopSignal::default());
        assert_eq!(test.advance(), Status::Running);
        assert_eq!(test.advance(), Status::Complete);
        assert_eq!(test.results()[0].outcome, Outcome::Branch(condition));
        assert_eq!(test.results()[1].id.as_str(), selected);
        assert_eq!(test.results()[1].outcome, Outcome::Message(None));
    };
    check(&draft, false, "missing_attachment");
    let change = first_change(Example::Review, draft.editor().document());
    draft.dispatch(change).unwrap();
    check(&draft, true, "ready_for_review");
    draft.dispatch(Command::Undo).unwrap();
    check(&draft, false, "missing_attachment");
}

#[test]
fn text_examples_distinguish_editor_validation_simulation_and_local_testing() {
    let mut code = Example::OrderCode.draft().unwrap();
    let before = code.to_bytes().unwrap();
    let doc = code.editor().document();
    assert!(matches!(
        Plan::validate(doc, &[]),
        Err(Problem::Unsupported(..))
    ));
    let invalid = Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: Id::new("remove_separators").unwrap(),
        binding: replace("from", ""),
    };
    assert_eq!(code.dispatch(invalid), Err(EditError::InvalidBinding));
    assert_eq!(code.to_bytes().unwrap(), before);
    assert_eq!(test_literal_draft(&before), Ok(11));
    assert!(!code.editor().can_undo());
    let trace = Example::Trace.draft().unwrap();
    assert!(matches!(
        Plan::validate(trace.editor().document(), &[]),
        Err(Problem::Unsupported(..))
    ));
    assert_eq!(
        test_literal_draft(&trace.to_bytes().unwrap()),
        Err(PreviewError::Unsupported)
    );
}
