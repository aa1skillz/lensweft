//! R4 shared-field batch authoring. One generic directed field, distinct
//! existing actions, final whole-document checks via the persisted draft.
use crate::{action_mut, Action, Binding, Change, EditError, EditorSession, Id, Input, UndoEntry};
use lensweft_catalog::{Kind, Role};
use std::collections::HashSet;

pub const MAX_SHARED_FIELD_EDITS: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectedFieldRole {
    Input,
    VariableInput,
    Output,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldEdit {
    pub node_id: Id,
    pub action: String,
    pub version: u32,
    pub role: DirectedFieldRole,
    pub change: Change,
}

impl FieldEdit {
    pub fn key(&self) -> &str {
        match &self.change {
            Change::Input { key, .. } | Change::Output { key, .. } => key,
        }
    }

    fn validate_field(&self) -> Result<(), EditError> {
        // These separately authenticated/symbolic host routes must never
        // acquire generic multi-step editing by merely naming a descriptor.
        if self.action.starts_with("excel.")
            || self.action.starts_with("word.")
            || self.action == crate::workflow::sort_binding::SORT_ID
            || crate::workflow::tabular_successor_requires_active_route(&self.action, self.version)
        {
            return Err(EditError::InvalidBinding);
        }
        let entry = lensweft_catalog::resolve(&self.action, Some(self.version))
            .map_err(|_| EditError::InvalidBinding)?;
        let Kind::Action(action) = &entry.kind else {
            return Err(EditError::InvalidBinding);
        };
        if entry.id != self.action || action.version != self.version {
            return Err(EditError::InvalidBinding);
        }
        let role = match (&self.role, &self.change) {
            (DirectedFieldRole::Input, Change::Input { .. }) => Role::Input,
            (
                DirectedFieldRole::VariableInput,
                Change::Input {
                    value: Some(Input::Variable(_)) | None,
                    ..
                },
            ) => Role::VariableInput,
            (DirectedFieldRole::Output, Change::Output { .. }) => Role::Output,
            _ => return Err(EditError::InvalidBinding),
        };
        let mut matches = action
            .fields
            .iter()
            .filter(|field| field.key == self.key() && field.role == role);
        if matches.next().is_none() || matches.next().is_some() {
            return Err(EditError::InvalidBinding);
        }
        Ok(())
    }
}

impl EditorSession {
    // Invoked only inside the existing detached preflight. No intermediate
    // revision/history allocation: one final candidate, one grouped Undo.
    pub(super) fn edit_fields(&mut self, edits: Vec<FieldEdit>) -> Result<(), EditError> {
        if !(2..=MAX_SHARED_FIELD_EDITS).contains(&edits.len()) {
            return Err(EditError::InvalidBinding);
        }
        let first = &edits[0];
        let mut seen = HashSet::with_capacity(edits.len());
        for edit in &edits {
            if edit.action != first.action
                || edit.version != first.version
                || edit.role != first.role
                || edit.key() != first.key()
                || edit.change != first.change
                || !seen.insert(edit.node_id.clone())
            {
                return Err(EditError::InvalidBinding);
            }
            edit.validate_field()?;
        }
        // Each change goes through the existing saved directed binding route.
        // Validate the full candidate only after all changed nodes are staged.
        let mut previous: Vec<(Id, Action)> = Vec::with_capacity(edits.len());
        for edit in edits {
            let incumbent = action_mut(&mut self.document.body, &edit.node_id)?;
            let candidate = incumbent.edited(Binding::Field {
                action: edit.action,
                version: edit.version,
                change: edit.change,
            })?;
            candidate.validate_scope(&self.document.variables)?;
            if *incumbent != candidate {
                previous.push((edit.node_id, std::mem::replace(incumbent, candidate)));
            }
        }
        if previous.is_empty() {
            return Ok(());
        }
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        self.record_edit(revision, state, UndoEntry::Fields { previous });
        Ok(())
    }
}
