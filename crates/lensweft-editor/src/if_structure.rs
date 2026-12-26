//! Same-scope structural removal of an exact typed If or loop subtree.
use super::{
    all_nodes, body_at, for_each_index, if_v2_index, try_index, BranchStep, EditError,
    EditorSession, Id, Node, UndoEntry, Variable, Variables,
};

pub(super) fn sequence_at<'a>(
    mut nodes: &'a [Node],
    scope: &[BranchStep],
) -> Result<&'a [Node], EditError> {
    for step in scope {
        nodes = nodes
            .iter()
            .find(|node| node.id() == &step.parent)
            .and_then(|node| node.branch(step.branch))
            .ok_or(EditError::InvalidScope)?;
    }
    Ok(nodes)
}

impl EditorSession {
    /// Resolve an exact live deletion's IDs before the durable encoder runs.
    /// This is a read-only inventory, never an independent edit permit.
    pub(super) fn container_deletion_ids(
        &self,
        workflow: &Id,
        revision: u64,
        scope: &[BranchStep],
        node_id: &Id,
    ) -> Result<Vec<Id>, EditError> {
        self.check_target(workflow, revision)?;
        let body = sequence_at(self.document().body(), scope)?;
        let index = if_v2_index(body, node_id)
            .or_else(|_| for_each_index(body, node_id))
            .or_else(|_| try_index(body, node_id))?;
        Ok(all_nodes(std::slice::from_ref(&body[index]))
            .map(|node| node.id().clone())
            .collect())
    }

    /// Called only by the existing detached command transaction. The old
    /// document contains this container, so the normal typed (and prior Text
    /// and Excel, as applicable) admission guards run before publication.
    pub(super) fn delete_container(
        &mut self,
        workflow: &Id,
        current_revision: u64,
        scope: Vec<BranchStep>,
        node_id: &Id,
        source_index: fn(&[Node], &Id) -> Result<usize, EditError>,
    ) -> Result<(), EditError> {
        self.check_target(workflow, current_revision)?;
        let next_revision = self.next_revision();
        let body = body_at(&mut self.document.body, &scope)?;
        let index = source_index(body, node_id)?;
        let revision = next_revision?;
        let state = self.last_issued.next()?;
        let node = body.remove(index);
        let locals = self.document.variables.take_loop_locals(&node);
        self.record_edit(
            revision,
            state,
            UndoEntry::Deletion {
                scope,
                index,
                node,
                locals,
            },
        );
        Ok(())
    }
}

// A deleted container may be, or may own, loops. Retire their declarations with the
// subtree and restore the exact declaration order on Undo.
impl Variables {
    fn take_loop_locals(&mut self, root: &Node) -> Vec<(usize, Variable, std::sync::Arc<()>)> {
        let items: std::collections::HashSet<_> = all_nodes(std::slice::from_ref(root))
            .flat_map(Node::loop_locals)
            .collect();
        let mut removed = Vec::new();
        if !items.is_empty() {
            for (index, var) in std::mem::take(&mut self.ordered).into_iter().enumerate() {
                if items.contains(&var.id) {
                    let token = self
                        .declaration_tokens
                        .remove(&var.id)
                        .expect("loop declaration");
                    removed.push((index, var, token));
                } else {
                    self.ordered.push(var);
                }
            }
            self.reindex();
        }
        removed
    }

    pub(super) fn restore_loop_locals(
        &mut self,
        removed: &[(usize, Variable, std::sync::Arc<()>)],
    ) {
        let mut rest = std::mem::take(&mut self.ordered).into_iter();
        for (index, var, token) in removed {
            self.declaration_tokens
                .insert(var.id.clone(), token.clone());
            self.ordered
                .extend(rest.by_ref().take(*index - self.ordered.len()));
            self.ordered.push(var.clone());
        }
        self.ordered.extend(rest);
        self.reindex();
    }

    pub(super) fn remove(&mut self, ids: &std::collections::HashSet<&Id>) {
        if !ids.is_empty() {
            self.ordered.retain(|var| !ids.contains(&var.id));
            self.declaration_tokens.retain(|id, _| !ids.contains(id));
            self.reindex();
        }
    }

    pub(super) fn reindex(&mut self) {
        self.by_id = self
            .ordered
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id.clone(), i))
            .collect();
    }
}
