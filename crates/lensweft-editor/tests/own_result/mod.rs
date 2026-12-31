//! A step may make the value that takes its result, with its own Undo.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Command, Scope,
};

/// Adds the step and its new values to a copy of the draft: one edit that the
/// file keeps, and one Undo that leaves neither of them.
#[track_caller]
pub fn is_made_in_one_edit(draft: &WorkflowDraft, add: Command) -> WorkflowDraft {
    let Command::InsertActionWithLocals {
        node_id, variables, ..
    } = &add
    else {
        panic!("a step with its own values");
    };
    let (step, new) = (node_id.clone(), variables.clone());
    let open = |bytes: &[u8]| match decode(bytes).unwrap() {
        OpenedWorkflow::Editable(draft) => draft,
        _ => panic!("the file must stay editable"),
    };
    let steps = |draft: &WorkflowDraft| draft.editor().document().body().to_vec();
    let values = |draft: &WorkflowDraft| draft.editor().document().variables().to_vec();

    let mut copy = open(&draft.to_bytes().unwrap());
    let (body, known) = (steps(&copy), values(&copy));
    copy.dispatch(add).unwrap();
    assert!(!new.is_empty() && new.iter().all(|value| value.scope == Scope::Local));
    assert!(values(&copy).strip_prefix(&known[..]) == Some(&new[..]));
    assert!(steps(&copy) != body, "{} is not there", step.as_str());
    assert_eq!(copy.editor().undo_depth(), 1);

    let bytes = copy.to_bytes().unwrap();
    let kept = open(&bytes);
    assert_eq!(kept.to_bytes().unwrap(), bytes);

    copy.dispatch(Command::Undo).unwrap();
    assert!(steps(&copy) == body && values(&copy) == known);
    assert_eq!(copy.editor().undo_depth(), 0);
    kept
}
