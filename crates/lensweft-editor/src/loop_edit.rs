//! Structural edits of one saved loop: remove, copy, choose its list, rename its item.
use super::{
    all_nodes, node_mut,
    workflow::{self, column_identity},
    Action, CatalogAction, EditError, EditorSession, Id, IfV2Condition, Input, InsertionSlot, Node,
    RowCell, Scalar, Scope, UndoEntry, Variable, WorkflowDocument,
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
                || self.document.has_step(node.id())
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

    /// Let a saved loop go through the rows of `table`. A cell keeps its
    /// variable, with a new name if it has one, or declares a fresh one; a
    /// variable whose cell is gone goes too. The caller proves the columns.
    pub(super) fn set_loop_rows(
        &mut self,
        node_id: &Id,
        table: Id,
        cells: Vec<(RowCell, Variable)>,
    ) -> Result<(), EditError> {
        let next = self.next_revision();
        let (items, saved) = rows_mut(&mut self.document.body, node_id)?;
        // Every session issues its columns anew. The same names in the same
        // table are no change.
        let same = *items == table
            && saved.len() == cells.len()
            && saved.iter().zip(&cells).all(|(old, (new, _))| {
                let name = old.column.saved_name();
                old.item == new.item && name.is_some() && name == new.column.saved_name()
            });
        let before = (items.clone(), saved.clone());
        *items = table;
        if !same {
            *saved = cells.iter().map(|(cell, _)| cell.clone()).collect();
        }
        let after = (items.clone(), saved.clone());

        let variables = self.document.variables.clone();
        let gone = before.1.iter().filter(|old| {
            let kept = cells.iter().any(|(cell, _)| cell.item == old.item);
            !kept
        });
        self.document
            .variables
            .remove(&gone.map(|cell| &cell.item).collect());
        // Two columns can take each other's name: the old names go first.
        let mut renamed = HashSet::new();
        for (index, (cell, local)) in cells.iter().enumerate() {
            if before.1.iter().any(|old| old.item == cell.item) {
                let at = self.document.variables.by_id[&cell.item];
                let variable = &mut self.document.variables.ordered[at];
                if variable.name != local.name {
                    variable.name = format!("\0{index}");
                    renamed.insert(cell.item.clone());
                }
            }
        }
        for (cell, local) in cells {
            if local.ty != Scalar::Text {
                return Err(EditError::InvalidBinding);
            }
            if before.1.iter().any(|old| old.item == cell.item) {
                let index = self.document.variables.by_id[&cell.item];
                if renamed.contains(&cell.item) {
                    self.validate_variable_name(&local.name, Some(&cell.item))?;
                    self.document.variables.ordered[index].name = local.name;
                }
            } else {
                self.validate_new_local(&local)?;
                self.push_local(local);
            }
        }
        if before == after && *variables == *self.document.variables {
            return Ok(());
        }
        let revision = next?;
        let state = self.last_issued.next()?;
        let (items, cells) = before;
        self.record_edit(
            revision,
            state,
            UndoEntry::LoopRows {
                node_id: node_id.clone(),
                items,
                cells,
                variables,
            },
        );
        Ok(())
    }

    pub(super) fn rename_for_each_item(
        &mut self,
        node_id: &Id,
        name: String,
    ) -> Result<(), EditError> {
        let Node::ForEach { item, .. } = node_mut(&mut self.document.body, node_id)? else {
            return Err(EditError::InvalidBinding);
        };
        let item = item.clone();
        self.rename_variable(&item, name)
    }

    /// Everything is proved before the first change.
    pub(super) fn change_for_each(
        &mut self,
        node_id: &Id,
        source: Id,
        name: String,
    ) -> Result<(), EditError> {
        let next = self.next_revision();
        let Node::ForEach {
            items, item, cells, ..
        } = node_mut(&mut self.document.body, node_id)?
        else {
            return Err(EditError::InvalidBinding);
        };
        let (before, item, cells) = (items.clone(), item.clone(), cells.clone());
        let index = { self.document.variables.by_id.get(&item) };
        let index = *index.ok_or(EditError::InvalidScope)?;
        let renames = self.document.variables.ordered[index].name != name;
        if renames {
            self.validate_variable_name(&name, Some(&item))?;
        } else if before == source {
            return Ok(());
        }
        let revision = next?;
        let state = self.last_issued.next()?;
        let variables = self.document.variables.clone();
        *for_each_items_mut(&mut self.document.body, node_id)? = source;
        self.document.variables.ordered[index].name = name;
        self.record_edit(
            revision,
            state,
            UndoEntry::LoopRows {
                node_id: node_id.clone(),
                items: before,
                cells,
                variables,
            },
        );
        Ok(())
    }

    pub(super) fn rename_variable(&mut self, id: &Id, name: String) -> Result<(), EditError> {
        let index = *self
            .document
            .variables
            .by_id
            .get(id)
            .ok_or(EditError::InvalidScope)?;
        if self.document.variables.ordered[index].name == name {
            return Ok(());
        }
        self.validate_variable_name(&name, Some(id))?;
        let revision = self.next_revision()?;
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

pub(super) fn rows_mut<'a>(
    body: &'a mut [Node],
    node_id: &Id,
) -> Result<(&'a mut Id, &'a mut Vec<RowCell>), EditError> {
    match node_mut(body, node_id)? {
        Node::ForEach { items, cells, .. } => Ok((items, cells)),
        _ => Err(EditError::InvalidBinding),
    }
}

impl EditorSession {
    /// Declarations that a container copy must supply, in declaration order.
    pub fn container_copy_declarations(&self, id: &Id) -> Option<Vec<&Variable>> {
        let source = all_nodes(self.document().body()).find(|node| node.id() == id)?;
        matches!(
            source,
            Node::IfV2 { .. } | Node::ForEach { .. } | Node::Try { .. }
        )
        .then(|| copy_declarations(self.document(), source))
    }
}

fn copy_declarations<'a>(document: &'a WorkflowDocument, source: &Node) -> Vec<&'a Variable> {
    let subtree: Vec<_> = all_nodes(std::slice::from_ref(source)).collect();
    let mut locals: HashSet<_> = subtree.iter().flat_map(|node| node.loop_locals()).collect();
    if matches!(source, Node::IfV2 { .. }) {
        let internal_ids: HashSet<_> = subtree.iter().map(|node| node.id()).collect();
        let mut produced = HashSet::new();
        for node in &subtree {
            match node {
                Node::Action {
                    action: Action::Catalog(action),
                    ..
                } => produced.extend(action.bindings().outputs.values()),
                Node::Call { outputs, .. } => produced.extend(outputs.values()),
                _ => {}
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
                Node::IfV2 { condition, .. } => {
                    for id in condition.variables() {
                        produced.remove(id);
                    }
                }
                Node::ForEach { items: id, .. } => {
                    produced.remove(id);
                }
                Node::Call {
                    inputs, outputs, ..
                } => {
                    let read = inputs.values().flat_map(Input::call_sources);
                    for id in outputs.values().chain(read) {
                        produced.remove(id);
                    }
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

pub(super) fn rename_copy(
    node: &mut Node,
    ids: &HashMap<&Id, &Id>,
    locals: &HashMap<&Id, &Id>,
    rebind_private: bool,
) -> Result<(), EditError> {
    rename_occurrence(node, ids, locals, locals, rebind_private)?;
    for branch in crate::Branch::ALL {
        if let Some(children) = node.branch_mut(branch) {
            for child in children {
                rename_copy(child, ids, locals, rebind_private)?;
            }
        }
    }
    Ok(())
}

pub(super) fn rename_occurrence(
    node: &mut Node,
    ids: &HashMap<&Id, &Id>,
    reads: &HashMap<&Id, &Id>,
    writes: &HashMap<&Id, &Id>,
    rebind_private: bool,
) -> Result<(), EditError> {
    let fresh = |id: &Id| {
        ids.get(id)
            .map(|id| (*id).clone())
            .ok_or(EditError::InvalidBinding)
    };
    let remap = |id: &mut Id| {
        if let Some(copied) = reads.get(id) {
            *id = (*copied).clone();
        }
    };
    let write = |id: &mut Id| {
        if let Some(copied) = writes.get(id) {
            *id = (*copied).clone();
        }
    };
    match node {
        Node::Control { id, .. } => *id = fresh(id)?,
        Node::Action { id, action } => {
            *id = fresh(id)?;
            // A saved table step names its table once more inside each column
            // reference. Both must follow the copy; no schema proof is issued.
            let table_step = action.is_table_step();
            if let Action::Catalog(action) = action {
                let typed = |action: &CatalogAction| {
                    workflow::typed_table::saved_typed_table(action).is_some()
                        || workflow::typed_join::saved_typed_join(action).is_some()
                        || workflow::typed_join::saved_compare(action).is_some()
                };
                let was_typed = typed(action);
                // Before the tables: their longer names can end the reading.
                action.rebind_rule_variables(reads)?;
                if table_step {
                    let literals = action.bindings.inputs.values_mut().filter_map(|input| {
                        if let Input::Json(literal) = input {
                            Some(literal)
                        } else {
                            None
                        }
                    });
                    for literal in literals.chain(action.sort_columns.as_mut()) {
                        column_identity::rebind_tables(literal, reads)?;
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
                    action.bindings.outputs.values_mut().for_each(write);
                }
            }
        }
        Node::Call {
            id,
            inputs,
            outputs,
            ..
        } => {
            *id = fresh(id)?;
            for input in inputs.values_mut() {
                match input {
                    Input::Variable(source) => remap(source),
                    Input::TextParts(parts) => parts.iter_mut().for_each(|part| part.rebind(reads)),
                    _ => {}
                }
            }
            if rebind_private {
                outputs.values_mut().for_each(write);
            }
        }
        Node::ForEach {
            id,
            item,
            items,
            cells,
            ..
        } => {
            *id = fresh(id)?;
            write(item);
            if rebind_private {
                remap(items);
            }
            for cell in cells {
                write(&mut cell.item);
                cell.column = cell.column.of_table(items);
            }
        }
        Node::If { id, .. } | Node::Try { id, .. } => *id = fresh(id)?,
        Node::IfV2 { id, condition, .. } => {
            *id = fresh(id)?;
            match condition {
                IfV2Condition::Variable(id) if rebind_private => remap(id),
                // These can also read what a copied loop declares.
                IfV2Condition::Rules(rules) => rules.rebind(remap),
                _ => {}
            }
        }
    }
    Ok(())
}
