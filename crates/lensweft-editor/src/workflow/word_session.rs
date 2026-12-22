//! Exact symbolic Word authoring. No runtime handles, Office or file effects.
use super::excel_session::declared;
use crate::{Bindings, EditError, Id, Input, Scalar, Scope, Variable};
use lensweft_catalog::{resolve, Choices, Effect, Field, FieldType, Kind, Role};

pub const OPEN_ID: &str = "word.open";
pub const FILL_ID: &str = "word.fill";
pub const SAVE_ID: &str = "word.save";
pub const EXPORT_PDF_ID: &str = "word.export_pdf";
pub const CLOSE_ID: &str = "word.close";
pub const VERSION: u32 = 1;
pub const WORD_ACTIONS: [&str; 5] = [OPEN_ID, FILL_ID, SAVE_ID, EXPORT_PDF_ID, CLOSE_ID];

pub fn is_id(id: &str) -> bool {
    WORD_ACTIONS.contains(&id)
}
pub fn fields(id: &str, version: u32) -> Option<&'static [Field]> {
    if version != VERSION || !is_id(id) {
        return None;
    }
    stock_word_authoring_fields(id, version)
}
/// Only signed descriptors whose complete symbolic contract already matches.
fn stock_word_authoring_fields(id: &str, version: u32) -> Option<&'static [Field]> {
    if version != 1 || !matches!(id, OPEN_ID | FILL_ID | CLOSE_ID) {
        return None;
    }
    let Kind::Action(action) = &resolve(id, Some(version)).ok()?.kind else {
        return None;
    };
    let exact = |field: &Field, key, role, ty, choices| {
        field.key == key
            && field.role == role
            && field.ty == ty
            && field.required
            && field.choices == choices
    };
    let session = |f| {
        exact(
            f,
            "session",
            Role::VariableInput,
            FieldType::WordSession,
            Choices::Unspecified,
        )
    };
    let path = |f| {
        exact(
            f,
            "path",
            Role::Input,
            FieldType::FilePath,
            Choices::Unspecified,
        )
    };
    let valid = match (id, action.fields) {
        ("word.open", [p, out]) => {
            action.effect == Effect::Conditional
                && action.capabilities == ["office.word", "file.read"]
                && path(p)
                && exact(
                    out,
                    "session",
                    Role::Output,
                    FieldType::WordSession,
                    Choices::Unspecified,
                )
        }
        ("word.fill", [s, mapping]) => {
            action.effect == Effect::Mutation
                && action.capabilities == ["office.word"]
                && session(s)
                && exact(
                    mapping,
                    "mapping",
                    Role::Input,
                    FieldType::Record,
                    Choices::Unspecified,
                )
        }
        ("word.close", [s, save]) => {
            action.effect == Effect::Conditional
                && action.capabilities == ["office.word"]
                && session(s)
                && exact(
                    save,
                    "save",
                    Role::Input,
                    FieldType::Boolean,
                    Choices::Unspecified,
                )
        }
        _ => false,
    };
    (action.version == 1 && valid).then_some(action.fields)
}

pub fn is_profile(id: &str, version: u32) -> bool {
    fields(id, version).is_some()
}
pub fn is_exact_session_field(field: &Field) -> bool {
    WORD_ACTIONS
        .iter()
        .filter_map(|id| fields(id, VERSION))
        .flatten()
        .any(|candidate| candidate.ty == FieldType::WordSession && std::ptr::eq(candidate, field))
}

struct Directed<'a> {
    session: &'a Id,
    path: Option<&'a Id>,
    mapping: Option<&'a Id>,
}

fn directed<'a>(id: &str, version: u32, b: &'a Bindings) -> Result<Directed<'a>, EditError> {
    use EditError::InvalidBinding;
    fields(id, version).ok_or(InvalidBinding)?;
    let reference = |key: &str| match b.inputs.get(key) {
        Some(Input::Variable(id)) => Ok(id),
        _ => Err(InvalidBinding),
    };
    let path = || match b.inputs.get("path") {
        Some(Input::FilePath(path)) if !path.trim().is_empty() => Ok(None),
        Some(Input::Variable(id)) => Ok(Some(id)),
        _ => Err(InvalidBinding),
    };
    let (session, path, mapping) = match (id, b.inputs.len(), b.outputs.len()) {
        (OPEN_ID, 1, 1) => (
            b.outputs.get("session").ok_or(InvalidBinding)?,
            path()?,
            None,
        ),
        (FILL_ID, 2, 0) => (reference("session")?, None, Some(reference("mapping")?)),
        (CLOSE_ID, 2, 0) if matches!(b.inputs.get("save"), Some(Input::Boolean(false))) => {
            (reference("session")?, None, None)
        }
        _ => return Err(InvalidBinding),
    };
    if path == Some(session) || mapping == Some(session) {
        return Err(InvalidBinding);
    }
    Ok(Directed {
        session,
        path,
        mapping,
    })
}

pub(crate) fn validate_binding_shape(
    id: &str,
    version: u32,
    b: &Bindings,
) -> Result<(), EditError> {
    directed(id, version, b).map(|_| ())
}
pub(crate) fn validate_bindings(
    id: &str,
    version: u32,
    b: &Bindings,
    variables: &[Variable],
) -> Result<(), EditError> {
    let Directed {
        session,
        path,
        mapping,
    } = directed(id, version, b)?;
    declared(variables, session, Scalar::WordSession, &[Scope::Local])?;
    if let Some(path) = path {
        declared(variables, path, Scalar::FilePath, &[Scope::Input])?;
    }
    if let Some(mapping) = mapping {
        declared(variables, mapping, Scalar::Record, &[Scope::Input])?;
    }
    Ok(())
}
