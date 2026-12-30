//! The value that the workflow file keeps for something a run asks for. With
//! one the run does not have to ask. A run is still given all its inputs by its
//! host: nothing here grants, reads or starts anything.
use crate::{
    Date, EditError, EditorSession, Id, Scalar, Scope, UndoEntry, Variable, Variables,
    WorkflowDocument, SET_VARIABLE_TEXT_MAX_BYTES,
};

/// Only plain values. Files, folders and tables are chosen for each run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SavedValue {
    Text(String),
    Integer(i64),
    Boolean(bool),
    Date(Date),
}

impl SavedValue {
    /// The types of an input that can have one.
    pub const TYPES: [Scalar; 4] = [Scalar::Text, Scalar::Integer, Scalar::Boolean, Scalar::Date];

    pub fn ty(&self) -> Scalar {
        match self {
            Self::Text(_) => Scalar::Text,
            Self::Integer(_) => Scalar::Integer,
            Self::Boolean(_) => Scalar::Boolean,
            Self::Date(_) => Scalar::Date,
        }
    }
}

impl Variables {
    fn check_saved(&self, variable: &Id, value: &SavedValue) -> Result<(), EditError> {
        let declared = self.by_id.get(variable).map(|at| &self.ordered[*at]);
        let declared = declared.ok_or(EditError::InvalidScope)?;
        value.check_for(declared)
    }
}

impl SavedValue {
    pub(super) fn check_for(&self, declared: &Variable) -> Result<(), EditError> {
        if declared.scope != Scope::Input {
            return Err(EditError::InvalidScope);
        }
        if declared.ty != self.ty() {
            return Err(EditError::InvalidBinding);
        }
        match self {
            SavedValue::Text(text) if text.len() > SET_VARIABLE_TEXT_MAX_BYTES => {
                Err(EditError::TextLimit {
                    max_bytes: SET_VARIABLE_TEXT_MAX_BYTES,
                })
            }
            _ => Ok(()),
        }
    }
}

impl WorkflowDocument {
    /// What the file keeps for this input. None: each run has to be told.
    pub fn saved_value(&self, variable: &Id) -> Option<&SavedValue> {
        self.variables.saved.get(variable)
    }

    pub(crate) fn with_saved_values(
        mut self,
        saved: impl IntoIterator<Item = (Id, SavedValue)>,
    ) -> Result<Self, EditError> {
        for (variable, value) in saved {
            self.variables.check_saved(&variable, &value)?;
            self.variables.saved.insert(variable, value);
        }
        Ok(self)
    }
}

impl EditorSession {
    pub(crate) fn set_saved_value(
        &mut self,
        variable: Id,
        value: Option<SavedValue>,
    ) -> Result<(), EditError> {
        let variables = &self.document.variables;
        match &value {
            Some(value) => variables.check_saved(&variable, value)?,
            None if !variables.by_id.contains_key(&variable) => {
                return Err(EditError::InvalidScope)
            }
            None => {}
        }
        if variables.saved.get(&variable) == value.as_ref() {
            return Ok(());
        }
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        let previous = self.document.variables.keep(&variable, value);
        self.record_edit(
            revision,
            state,
            UndoEntry::SavedValue { variable, previous },
        );
        Ok(())
    }
}

impl Variables {
    /// Gives back the value that was there.
    pub(crate) fn keep(&mut self, variable: &Id, value: Option<SavedValue>) -> Option<SavedValue> {
        match value {
            Some(value) => self.saved.insert(variable.clone(), value),
            None => self.saved.remove(variable),
        }
    }
}
