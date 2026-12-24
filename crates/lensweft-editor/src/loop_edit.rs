//! Structural edits of one saved loop: remove, copy, choose its list, rename its item.
use super::{
    all_nodes, node_mut,
    workflow::{self, column_identity},
    Action, CatalogAction, EditError, EditorSession, Id, IfV2Condition, Input, InsertionSlot, Node,
    Scope, UndoEntry, Variable, WorkflowDocument,
};
use std::collections::{HashMap, HashSet};

impl EditorSession {
    /// Declare fresh lexical items and private locals as part of one insertion.
    pub(super) fn duplicate_container(
        &mut self,
        slot: InsertionSlot,
        source_id: &Id,
        nodes: Vec<(Id, Id)>,
        locals: Vec<(Id, Variable)>,
        source_index: fn(&[Node], &Id) -> Result<usize, EditError>,
    ) -> Result<(), EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        let revision = self.next_revision()?;
        let body = super::body_at(&mut self.document.body, &slot.scope)?;
        let source = source_index(body, source_id)?;
        let index = slot.index_in(body)?;
        if source + 1 != index {
            return Err(EditError::InvalidAnchors);
        }
        let mut copy = body[source].clone();
        let ids: HashMap<_, _> = nodes.iter().map(|(old, new)| (old, new)).collect();
        let fresh_locals: HashMap<_, _> = locals.iter().map(|(old, var)| (old, &var.id)).collect();
        let is_if = matches!(copy, Node::IfV2 { .. });
        let required = copy_declarations(self.document(), &copy);
        if nodes.len() != all_nodes(std::slice::from_ref(&copy)).count()
            || ids.len() != nodes.len()
            || required.len() != locals.len()
            || fresh_locals.len() != locals.len()
            || required.iter().any(|original| {
                !locals.iter().any(|(old, new)| {
                    old == &original.id && new.ty == original.ty && new.scope == original.scope
                })
            })
        {
            return Err(EditError::InvalidBinding);
        }
        rename_copy(&mut copy, &ids, &fresh_locals, is_if)?;
        let state = self.last_issued.next()?;
        // Each declaration is checked against those already added, and each
        // node ID against live nodes, declarations and the rest of the copy.
        for (_, local) in &locals {
            if is_if {
                // Scope and type were matched to the original declaration above.
                self.validate_declaration(&local.id, &local.name)?;
            } else {
                self.validate_new_local(local)?;
            }
            self.push_local(local.clone());
        }
        let mut seen = HashSet::new();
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
                added_locals: locals.len(),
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

impl EditorSession {
    /// Declarations that a container copy must supply, in declaration order.
    pub fn container_copy_declarations(&self, id: &Id) -> Option<Vec<&Variable>> {
        let source = all_nodes(self.document().body()).find(|node| node.id() == id)?;
        matches!(source, Node::IfV2 { .. } | Node::ForEach { .. })
            .then(|| copy_declarations(self.document(), source))
    }
}

fn copy_declarations<'a>(document: &'a WorkflowDocument, source: &Node) -> Vec<&'a Variable> {
    let subtree: Vec<_> = all_nodes(std::slice::from_ref(source)).collect();
    let mut locals: HashSet<_> = subtree
        .iter()
        .filter_map(|node| match node {
            Node::ForEach { item, .. } => Some(item),
            _ => None,
        })
        .collect();
    if matches!(source, Node::IfV2 { .. }) {
        let internal_ids: HashSet<_> = subtree.iter().map(|node| node.id()).collect();
        let mut produced = HashSet::new();
        for node in &subtree {
            if let Node::Action {
                action: Action::Catalog(action),
                ..
            } = node
            {
                produced.extend(action.bindings().outputs.values());
            }
        }
        // Share variables that participate in the enclosing workflow. Rebind
        // the private declarations whose reads and writes belong to this copy.
        for node in all_nodes(document.body()).filter(|node| !internal_ids.contains(node.id())) {
            match node {
                Node::Action {
                    action: Action::Catalog(action),
                    ..
                } => {
                    let bindings = action.bindings();
                    for id in bindings
                        .outputs
                        .values()
                        .chain(bindings.inputs.values().filter_map(|value| {
                            if let Input::Variable(id) = value {
                                Some(id)
                            } else {
                                None
                            }
                        }))
                    {
                        produced.remove(id);
                    }
                    for (id, _) in action.rule_variables() {
                        produced.remove(&id);
                    }
                }
                Node::IfV2 {
                    condition: IfV2Condition::Variable(id),
                    ..
                }
                | Node::ForEach { items: id, .. } => {
                    produced.remove(id);
                }
                _ => {}
            }
        }
        locals.extend(produced);
    }
    document
        .variables()
        .iter()
        .filter(|var| var.scope == Scope::Local && locals.contains(&var.id))
        .collect()
}

fn rename_copy(
    node: &mut Node,
    ids: &HashMap<&Id, &Id>,
    locals: &HashMap<&Id, &Id>,
    rebind_private: bool,
) -> Result<(), EditError> {
    let fresh = |id: &Id| {
        ids.get(id)
            .map(|id| (*id).clone())
            .ok_or(EditError::InvalidBinding)
    };
    let remap = |id: &mut Id| {
        if let Some(copied) = locals.get(id) {
            *id = (*copied).clone();
        }
    };
    match node {
        Node::Action { id, action } => {
            *id = fresh(id)?;
            // A saved table step names its table once more inside each column
            // reference. Both must follow the copy; no schema proof is issued.
            let table_step = action.id() == workflow::sort_binding::SORT_ID
                || workflow::tabular_successor_requires_active_route(action.id(), action.version());
            if let Action::Catalog(action) = action {
                let typed = |action: &CatalogAction| {
                    workflow::typed_table::saved_typed_table(action).is_some()
                        || workflow::typed_join::saved_typed_join(action).is_some()
                };
                let was_typed = typed(action);
                // Before the tables: their longer names can end the reading.
                action.rebind_rule_variables(locals)?;
                if table_step {
                    let literals = action.bindings.inputs.values_mut().filter_map(|input| {
                        if let Input::Json(literal) = input {
                            Some(literal)
                        } else {
                            None
                        }
                    });
                    for literal in literals.chain(action.sort_columns.as_mut()) {
                        column_identity::rebind_tables(literal, locals)?;
                    }
                }
                for input in action.bindings.inputs.values_mut() {
                    if let Input::Variable(source) = input {
                        remap(source);
                    }
                }
                // The new names can take the settings over their size.
                if was_typed && !typed(action) {
                    return Err(EditError::InvalidBinding);
                }
                if rebind_private {
                    action.bindings.outputs.values_mut().for_each(remap);
                }
            }
        }
        Node::ForEach {
            id,
            item,
            items,
            body,
        } => {
            *id = fresh(id)?;
            remap(item);
            if rebind_private {
                remap(items);
            }
            for child in body {
                rename_copy(child, ids, locals, rebind_private)?;
            }
        }
        Node::If {
            id,
            then_body,
            else_body,
            ..
        } => {
            *id = fresh(id)?;
            for child in then_body.iter_mut().chain(else_body) {
                rename_copy(child, ids, locals, rebind_private)?;
            }
        }
        Node::IfV2 {
            id,
            condition,
            then_body,
            else_body,
        } => {
            *id = fresh(id)?;
            if let (true, IfV2Condition::Variable(id)) = (rebind_private, condition) {
                remap(id);
            }
            for child in then_body.iter_mut().chain(else_body) {
                rename_copy(child, ids, locals, rebind_private)?;
            }
        }
    }
    Ok(())
}
