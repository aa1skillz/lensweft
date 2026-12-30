//! Every choice constructs a fresh, pathless document using the normal editor.
//! A template is data, not a path to overwrite or permission to execute it.
use lensweft_editor::{
    EditorSession, Id, Node, Scope, Variable, WorkflowDocument,
    workflow::{OpenedWorkflow, WorkflowDraft, WorkflowError, decode},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Example {
    Blank,
    Review,
    OrderCode,
    Trace,
    CleanCode,
    DueDate,
    EachItem,
    Bill,
    ReadJson,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StarterShape {
    pub steps: usize,
    pub inputs: usize,
    pub locals: usize,
    pub outputs: usize,
}

pub(crate) struct StarterMetadata {
    pub(crate) shape: StarterShape,
    pub(crate) actions: Vec<&'static lensweft_catalog::Entry>,
    pub(crate) declarations: Vec<Variable>,
}

impl Example {
    /// The same local embedded draft used by Create. Only authored
    /// declaration metadata and resolved action names are projected.
    pub(crate) fn starter_metadata(self) -> Result<StarterMetadata, WorkflowError> {
        fn collect(nodes: &[Node], actions: &mut Vec<&'static lensweft_catalog::Entry>) {
            for node in nodes {
                match node {
                    Node::Action { action, .. } => {
                        if let Ok(entry) =
                            lensweft_catalog::resolve(action.id(), Some(action.version()))
                            && !actions.iter().any(|existing| existing.id == entry.id)
                        {
                            actions.push(entry);
                        }
                    }
                    // The examples have no subflow.
                    Node::Control { .. } | Node::Call { .. } => {}
                    Node::ForEach { body, .. } => collect(body, actions),
                    Node::Try {
                        body, catch_body, ..
                    } => {
                        collect(body, actions);
                        collect(catch_body, actions);
                    }
                    Node::If {
                        then_body,
                        else_body,
                        ..
                    }
                    | Node::IfV2 {
                        then_body,
                        else_body,
                        ..
                    } => {
                        collect(then_body, actions);
                        collect(else_body, actions);
                    }
                }
            }
        }

        let draft = self.draft()?;
        let doc = draft.editor().document();
        let mut shape = StarterShape {
            steps: doc.body().len(),
            inputs: 0,
            locals: 0,
            outputs: 0,
        };
        for variable in doc.variables() {
            match variable.scope {
                Scope::Input => shape.inputs += 1,
                Scope::Local => shape.locals += 1,
                Scope::Output => shape.outputs += 1,
            }
        }
        let mut actions = Vec::new();
        collect(doc.body(), &mut actions);
        Ok(StarterMetadata {
            shape,
            actions,
            declarations: doc.variables().to_vec(),
        })
    }

    // New is a distinct action, not another template.
    pub(crate) const ALL: &[Self] = &[Self::Review, Self::OrderCode, Self::Trace];

    /// Those that come with an ID of their own.
    const EXAMPLES: &[Self] = &[
        Self::Review,
        Self::OrderCode,
        Self::Trace,
        Self::CleanCode,
        Self::DueDate,
        Self::EachItem,
        Self::Bill,
        Self::ReadJson,
    ];

    pub(crate) fn draft(self) -> Result<WorkflowDraft, WorkflowError> {
        let bytes: &[u8] = match self {
            Self::Blank => {
                let doc = Id::new(&fresh_id())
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
            Self::CleanCode => include_bytes!("../samples/start-order-code.lwflow"),
            Self::DueDate => include_bytes!("../samples/start-due-date.lwflow"),
            Self::EachItem => include_bytes!("../samples/start-list.lwflow"),
            Self::Bill => include_bytes!("../samples/start-bill.lwflow"),
            Self::ReadJson => include_bytes!("../samples/start-json.lwflow"),
        };
        match decode(bytes)? {
            OpenedWorkflow::Editable(draft) => Ok(draft),
            OpenedWorkflow::ReadOnly(_) => Err(WorkflowError::Invalid("read-only example")),
        }
    }
}

/// Every new workflow has an ID of its own, so its runs can be told from those
/// of another one with the same name.
fn fresh_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    let part = || RandomState::new().hash_one(std::time::SystemTime::now());
    format!("workflow-{:016x}{:016x}", part(), part())
}

/// Many workflows can have this ID: new ones had it before each got its own,
/// and what starts from an example keeps the ID of the example.
pub(crate) fn is_shared_id(id: &Id) -> bool {
    static SHARED: std::sync::OnceLock<Vec<Id>> = std::sync::OnceLock::new();
    id.as_str() == "untitled"
        || SHARED
            .get_or_init(|| {
                let drafts = Example::EXAMPLES.iter().filter_map(|one| one.draft().ok());
                drafts
                    .map(|draft| draft.editor().document().id().clone())
                    .collect()
            })
            .contains(id)
}

#[cfg(test)]
#[path = "onboarding_test.rs"]
mod tests;
