//! Same-scope structural removal of an exact typed If subtree.
use super::{
    all_nodes, body_at, if_v2_index, Branch, BranchStep, EditError, EditorSession, Id, Node,
    UndoEntry,
};

fn sequence_at<'a>(mut nodes: &'a [Node], scope: &[BranchStep]) -> Result<&'a [Node], EditError> {
    for step in scope {
        let (then_body, else_body) = nodes
            .iter()
            .find(|node| node.id() == &step.parent)
            .and_then(Node::if_branches)
            .ok_or(EditError::InvalidScope)?;
        nodes = match step.branch {
            Branch::Then => then_body,
            Branch::Else => else_body,
        };
    }
    Ok(nodes)
}

impl EditorSession {
    /// Resolve an exact live deletion's IDs before the durable encoder runs.
    /// This is a read-only inventory, never an independent edit permit.
    pub(super) fn if_v2_deletion_ids(
        &self,
        workflow: &Id,
        revision: u64,
        scope: &[BranchStep],
        node_id: &Id,
    ) -> Result<Vec<Id>, EditError> {
        self.check_target(workflow, revision)?;
        let body = sequence_at(self.document().body(), scope)?;
        let index = if_v2_index(body, node_id)?;
        Ok(all_nodes(std::slice::from_ref(&body[index]))
            .map(|node| node.id().clone())
            .collect())
    }

    /// Called only by the existing detached command transaction. The old
    /// document contains this typed If, so the normal typed (and prior Text
    /// and Excel, as applicable) admission guards run before publication.
    pub(super) fn delete_if_v2(
        &mut self,
        workflow: &Id,
        current_revision: u64,
        scope: Vec<BranchStep>,
        node_id: &Id,
    ) -> Result<(), EditError> {
        self.check_target(workflow, current_revision)?;
        let next_revision = self.next_revision();
        let body = body_at(&mut self.document.body, &scope)?;
        let index = if_v2_index(body, node_id)?;
        let revision = next_revision?;
        let state = self.last_issued.next()?;
        let node = body.remove(index);
        self.record_edit(revision, state, UndoEntry::Deletion { scope, index, node });
        Ok(())
    }
}
