//! The values that take the results of a step.
//!
//! A step and the values it makes are one edit. Which type a result has is
//! read from the catalog: no action has a rule of its own here.
use std::sync::Arc;

use lensweft_catalog::{FieldType, Kind, Role};

use crate::{
    action_mut, Action, Binding, Change, EditError, EditorSession, Id, Scalar, Scope, UndoEntry,
    Variable, Variables,
};

/// The type of the value that takes this result, where the catalog gives one
/// and a workflow can keep it. `None` for a result of any type: there the
/// settings of the step decide.
pub fn result_type(id: &str, version: u32, key: &str) -> Option<Scalar> {
    let entry = lensweft_catalog::resolve(id, Some(version)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    let result = |field: &&lensweft_catalog::Field| field.role == Role::Output && field.key == key;
    value_type(&action.fields.iter().find(result)?.ty)
}

fn value_type(ty: &FieldType) -> Option<Scalar> {
    Some(match ty {
        FieldType::Text => Scalar::Text,
        FieldType::Boolean => Scalar::Boolean,
        FieldType::Integer => Scalar::Integer,
        FieldType::Date => Scalar::Date,
        FieldType::List => Scalar::List,
        FieldType::Record => Scalar::Record,
        FieldType::DataTable => Scalar::DataTable,
        FieldType::JSON => Scalar::Json,
        FieldType::FilePath => Scalar::FilePath,
        FieldType::FolderPath => Scalar::FolderPath,
        FieldType::ExcelSession => Scalar::ExcelSession,
        FieldType::WordSession => Scalar::WordSession,
        FieldType::BrowserSession => Scalar::BrowserSession,
        _ => return None,
    })
}

impl Action {
    /// A new step without something that it needs. A saved one can be loaded
    /// like that, so that it can be repaired.
    pub(super) fn misses_an_input(&self) -> bool {
        match self {
            Self::Log { message } => message.trim().is_empty(),
            Self::Catalog(step) => step.incomplete_input() || step.new_file_list_folder_is_blank(),
        }
    }

    /// The type of a new value that this saved step can write its result to
    /// instead. `None` where the result of the step cannot be changed alone.
    pub fn new_result_type(&self, key: &str) -> Option<Scalar> {
        let ty = result_type(self.id(), self.version(), key)?;
        let Self::Catalog(step) = self else {
            return None;
        };
        let change = Change::Output {
            key: key.into(),
            value: step.bindings().outputs.get(key).cloned(),
        };
        let again = Binding::Field {
            action: self.id().into(),
            version: self.version(),
            change,
        };
        self.edited(again).ok().map(|_| ty)
    }
}

impl Variables {
    pub(super) fn push(&mut self, variable: Variable) {
        self.declaration_tokens
            .insert(variable.id.clone(), Arc::new(()));
        self.by_id.insert(variable.id.clone(), self.ordered.len());
        self.ordered.push(variable);
    }
}

impl EditorSession {
    /// The values the document would have with these new ones, once each of
    /// them can be declared and takes a result of the step.
    pub(super) fn variables_with(
        &self,
        action: &Action,
        results: &[Variable],
    ) -> Result<Variables, EditError> {
        let Action::Catalog(step) = action else {
            return Err(EditError::InvalidBinding);
        };
        let mut known = Variables::clone(&self.document.variables);
        for (index, result) in results.iter().enumerate() {
            if result.scope != Scope::Local {
                return Err(EditError::InvalidScope);
            }
            self.validate_declaration(&result.id, &result.name)?;
            let same = |other: &Variable| {
                other.id == result.id || other.name.to_lowercase() == result.name.to_lowercase()
            };
            if results[..index].iter().any(same) {
                return Err(EditError::InvalidVariableName);
            }
            if !step.bindings().outputs.values().any(|to| to == &result.id) {
                return Err(EditError::InvalidBinding);
            }
            known.push(result.clone());
        }
        Ok(known)
    }

    pub(super) fn set_binding_with_local(
        &mut self,
        node_id: Id,
        action_id: String,
        version: u32,
        output: String,
        local: Variable,
    ) -> Result<(), EditError> {
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        let incumbent = action_mut(&mut self.document.body, &node_id)?;
        if (incumbent.id(), incumbent.version()) != (action_id.as_str(), version) {
            return Err(EditError::InvalidBinding);
        }
        // The same directed edit as for a value that is there already.
        let candidate = incumbent.edited(Binding::Field {
            action: action_id,
            version,
            change: Change::Output {
                key: output,
                value: Some(local.id.clone()),
            },
        })?;
        let known = self.variables_with(&candidate, std::slice::from_ref(&local))?;
        candidate.validate_scope(&known)?;
        let local_id = local.id.clone();
        let incumbent = action_mut(&mut self.document.body, &node_id)?;
        let previous = std::mem::replace(incumbent, candidate);
        self.push_local(local);
        self.record_edit(
            revision,
            state,
            UndoEntry::BindingWithLocal {
                node_id,
                previous,
                local_id,
            },
        );
        Ok(())
    }

    /// The saved step takes these settings, if a new step at its place could
    /// have them.
    pub(super) fn change_action(
        &mut self,
        node_id: &Id,
        action: Action,
        results: Vec<Variable>,
    ) -> Result<(), EditError> {
        let mut document = self.document.clone();
        let saved = action_mut(&mut document.body, node_id)?;
        let same = (saved.id(), saved.version()) == (action.id(), action.version());
        if !same || action.is_table_step() {
            return Err(EditError::InvalidBinding);
        }
        if *saved == action && results.is_empty() {
            return Ok(());
        }
        if action.misses_an_input() || results.iter().any(|result| result.id == *node_id) {
            return Err(EditError::InvalidBinding);
        }
        action.check_set_text(Some(saved))?;
        if results.is_empty() {
            action.validate_scope(&self.document.variables)?;
        } else {
            action.validate_scope(&self.variables_with(&action, &results)?)?;
        }
        *saved = action;
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        let before = std::mem::replace(&mut self.document, document);
        for result in results {
            self.push_local(result);
        }
        self.record_edit(revision, state, UndoEntry::Document(Box::new(before)));
        Ok(())
    }
}
