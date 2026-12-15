//! Every choice constructs a fresh, pathless document using the normal editor.
//! A template is data, not a path to overwrite or permission to execute it.
use lensweft_editor::{
    EditorSession, Id, WorkflowDocument,
    workflow::{OpenedWorkflow, WorkflowDraft, WorkflowError, decode},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Example {
    Blank,
    Review,
    OrderCode,
    Trace,
}

impl Example {
    // New is a distinct action, not another template.
    pub(crate) const ALL: &[Self] = &[Self::Review, Self::OrderCode, Self::Trace];

    pub(crate) fn draft(self) -> Result<WorkflowDraft, WorkflowError> {
        let bytes: &[u8] = match self {
            Self::Blank => {
                let doc = Id::new("untitled")
                    .and_then(|id| WorkflowDocument::new(id, 0, Vec::new()))
                    .map_err(|_| WorkflowError::Invalid("blank workflow"))?;
                return Ok(WorkflowDraft::new(
                    "Untitled workflow",
                    EditorSession::new(doc),
                ));
            }
            Self::Review => include_bytes!("../samples/route-request.lwflow"),
            Self::OrderCode => include_bytes!("../samples/test-portable-text.lwflow"),
            Self::Trace => include_bytes!("../samples/typed-provenance.lwflow"),
        };
        match decode(bytes)? {
            OpenedWorkflow::Editable(draft) => Ok(draft),
            OpenedWorkflow::ReadOnly(_) => Err(WorkflowError::Invalid("read-only example")),
        }
    }
}

#[cfg(test)]
#[path = "onboarding_test.rs"]
mod tests;
