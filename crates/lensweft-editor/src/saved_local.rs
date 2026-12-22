//! Closed saved-output Local declaration admission for existing authoring profiles.
//! This is a pure Editor transaction, not a Runtime capability or a new type.
use lensweft_catalog::{Choices, FieldType, Kind, Role};

use crate::{
    action_mut, Binding, Change, EditError, EditorSession, Id, Scalar, UndoEntry, Variable,
};

/// Return the canonical local type for an exact reviewed directed output.
/// The query is a presentation aid, not proof of current document eligibility:
/// the actual command rechecks the selected saved action, declaration, scope,
/// whole-document flow dependencies, and wire size before publication.
pub fn saved_local_output_type(id: &str, version: u32, role: &Role, key: &str) -> Option<Scalar> {
    if version != 1 || role != &Role::Output {
        return None;
    }
    let (scalar, field_type) = match (id, key) {
        ("text.trim" | "text.replace", "text") | ("text.sanitize_filename", "name") => {
            (Scalar::Text, FieldType::Text)
        }
        ("text.split", "parts") => (Scalar::List, FieldType::List),
        ("date.boundary", "date") => (Scalar::Date, FieldType::Date),
        ("data.lookup", "record") => (Scalar::Record, FieldType::Record),
        _ => return None,
    };
    let entry = lensweft_catalog::resolve(id, Some(version)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    let mut fields = action
        .fields
        .iter()
        .filter(|field| &field.role == role && field.key == key);
    let field = fields.next()?;
    (fields.next().is_none()
        && field.ty == field_type
        && field.required
        && field.choices == Choices::Unspecified)
        .then_some(scalar)
}

impl EditorSession {
    pub(super) fn set_binding_with_local(
        &mut self,
        node_id: Id,
        action_id: String,
        version: u32,
        output: String,
        local: Variable,
    ) -> Result<(), EditError> {
        let ty = saved_local_output_type(&action_id, version, &Role::Output, &output)
            .ok_or(EditError::InvalidBinding)?;
        if local.ty != ty {
            return Err(EditError::InvalidBinding);
        }
        self.validate_new_local(&local)?;
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        let incumbent = action_mut(&mut self.document.body, &node_id)?;
        if (incumbent.id(), incumbent.version()) != (action_id.as_str(), version) {
            return Err(EditError::InvalidBinding);
        }
        // Construct the only permitted mutation, through the existing exact
        // action editor. A prospective Local participates in type/scope checks
        // but is not declared until the full candidate is valid.
        let candidate = incumbent.edited(Binding::Field {
            action: action_id,
            version,
            change: Change::Output {
                key: output,
                value: Some(local.id.clone()),
            },
        })?;
        candidate.validate_scope_with_local(&self.document.variables, Some(&local))?;
        let local_id = local.id.clone();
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
}
