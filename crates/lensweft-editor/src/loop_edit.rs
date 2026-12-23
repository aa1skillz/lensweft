//! Structural edits of one saved loop: remove, copy, choose its list, rename its item.
use super::{
    all_nodes, for_each_index, node_mut, workflow, Action, EditError, EditorSession, Id, Input,
    InsertionSlot, Node, UndoEntry, Variable,
};
use std::collections::HashMap;

impl EditorSession {
    /// Copy one loop into the gap directly after it, as a single edit. The
    /// caller names a fresh ID for every node and a fresh item for every loop
    /// of the subtree. Reads of a copied item follow the copy; every other
    /// reference and destination stays the same, as when one step is copied.
    pub(super) fn duplicate_for_each(
        &mut self,
        slot: InsertionSlot,
        source_id: &Id,
        nodes: Vec<(Id, Id)>,
        items: Vec<(Id, Variable)>,
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        let revision = self.next_revision()?;
        let body = super::body_at(&mut self.document.body, &slot.scope)?;
        let source = for_each_index(body, source_id)?;
        let index = slot.index_in(body)?;
        if source + 1 != index {
            return Err(EditError::InvalidAnchors);
        }
        let mut copy = body[source].clone();
        let ids: HashMap<_, _> = nodes.iter().map(|(old, new)| (old, new)).collect();
        let fresh_items: HashMap<_, _> = items.iter().map(|(old, var)| (old, &var.id)).collect();
        let count = all_nodes(std::slice::from_ref(&copy)).count();
        let loops = all_nodes(std::slice::from_ref(&copy))
            .filter(|node| matches!(node, Node::ForEach { .. }))
            .count();
        if (nodes.len(), items.len()) != (count, loops)
            || (ids.len(), fresh_items.len()) != (count, loops)
        {
            return Err(EditError::InvalidBinding);
        }
        rename_copy(&mut copy, &ids, &fresh_items)?;
        let state = self.last_issued.next()?;
        // Each declaration is checked against those already added, and each
        // node ID against live nodes, declarations and the rest of the copy.
        for (_, item) in &items {
            self.validate_new_local(item)?;
            self.push_local(item.clone());
        }
        let mut seen = std::collections::HashSet::new();
        for node in all_nodes(std::slice::from_ref(&copy)) {
            if !seen.insert(node.id())
                || node.id() == self.document.id()
                || self.document.variables.by_id.contains_key(node.id())
                || all_nodes(self.document.body()).any(|live| live.id() == node.id())
            {
                return Err(EditError::DuplicateNode(node.id().clone()));
            }
        }
        super::body_at(&mut self.document.body, &slot.scope)?.insert(index, copy);
        self.record_edit(
            revision,
            state,
            UndoEntry::Insertion {
                scope: slot.scope,
                index,
                added_locals: items.len(),
            },
        );
        Ok(())
    }

    pub(super) fn set_for_each_items(&mut self, node_id: Id, source: Id) -> Result<(), EditError> {
        let next = self.next_revision();
        let items = for_each_items_mut(&mut self.document.body, &node_id)?;
        if *items == source {
            return Ok(());
        }
        let revision = next?;
        let state = self.last_issued.next()?;
        let previous = std::mem::replace(items, source);
        self.record_edit(
            revision,
            state,
            UndoEntry::ForEachItems { node_id, previous },
        );
        Ok(())
    }

    pub(super) fn rename_for_each_item(
        &mut self,
        node_id: &Id,
        name: String,
    ) -> Result<(), EditError> {
        let next = self.next_revision();
        let Node::ForEach { item, .. } = node_mut(&mut self.document.body, node_id)? else {
            return Err(EditError::InvalidBinding);
        };
        let item = item.clone();
        let index = *self
            .document
            .variables
            .by_id
            .get(&item)
            .ok_or(EditError::InvalidScope)?;
        if self.document.variables.ordered[index].name == name {
            return Ok(());
        }
        self.validate_variable_name(&name, Some(&item))?;
        let revision = next?;
        let state = self.last_issued.next()?;
        let previous = std::mem::replace(&mut self.document.variables.ordered[index].name, name);
        self.record_edit(revision, state, UndoEntry::VariableName { index, previous });
        Ok(())
    }
}

pub(super) fn for_each_items_mut<'a>(
    body: &'a mut [Node],
    node_id: &Id,
) -> Result<&'a mut Id, EditError> {
    match node_mut(body, node_id)? {
        Node::ForEach { items, .. } => Ok(items),
        _ => Err(EditError::InvalidBinding),
    }
}

fn rename_copy(
    node: &mut Node,
    ids: &HashMap<&Id, &Id>,
    items: &HashMap<&Id, &Id>,
) -> Result<(), EditError> {
    let fresh = |id: &Id| {
        ids.get(id)
            .map(|id| (*id).clone())
            .ok_or(EditError::InvalidBinding)
    };
    match node {
        Node::Action { id, action } => {
            *id = fresh(id)?;
            // These table steps are only authored through their live provider.
            if action.id() == workflow::sort_binding::SORT_ID
                || workflow::tabular_successor_requires_active_route(action.id(), action.version())
            {
                return Err(EditError::InvalidBinding);
            }
            if let Action::Catalog(action) = action {
                for input in action.bindings.inputs.values_mut() {
                    if let Input::Variable(source) = input {
                        if let Some(copied) = items.get(source) {
                            *source = (*copied).clone();
                        }
                    }
                }
            }
        }
        Node::ForEach { id, item, body, .. } => {
            *id = fresh(id)?;
            *item = (*items.get(item).ok_or(EditError::InvalidBinding)?).clone();
            for child in body {
                rename_copy(child, ids, items)?;
            }
        }
        Node::If {
            id,
            then_body,
            else_body,
            ..
        }
        | Node::IfV2 {
            id,
            then_body,
            else_body,
            ..
        } => {
            *id = fresh(id)?;
            for child in then_body.iter_mut().chain(else_body) {
                rename_copy(child, ids, items)?;
            }
        }
    }
    Ok(())
}
