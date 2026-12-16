//! Canonical row selection for existing Studio BindingForms only.
use super::{Entry, Field, FormMode};
use crate::catalog::action_factory::{ActionIdentity, CatalogAuthoring, FieldIdentity, present};

// Factory selects canonical rows only; it never validates or applies a
// binding and never confers execution authority. Consumer opt-in stays below.
pub(super) fn factory_fields(
    action: ActionIdentity<'static>,
    request: Option<FieldIdentity<'static>>,
) -> Option<Vec<&'static Field>> {
    let properties = present(action).ok()?;
    if properties.identity != action || properties.authoring != CatalogAuthoring::BindingForm {
        return None;
    }
    let fields = match request {
        Some(identity) => vec![properties.field(identity)?.descriptor],
        None => properties
            .fields()
            .iter()
            .map(|row| row.descriptor)
            .collect(),
    };
    (!fields.is_empty()).then_some(fields)
}

pub(super) fn form_fields(entry: &Entry, mode: FormMode) -> Option<Vec<&'static Field>> {
    // This is a consumer migration gate, not a second catalog. It cannot
    // add a field, binding mode, insertable action, or execution authority.
    let exact_single = match entry.id {
        "text.trim" | "text.replace" | "date.boundary" => false,
        "text.split" | "text.sanitize_filename" | "data.lookup" => true,
        _ => {
            return Some(
                entry
                    .fields()
                    .filter(|field| match mode {
                        FormMode::Single(key) => key.role == field.role && key.key == field.key,
                        FormMode::Insert | FormMode::All => true,
                    })
                    .collect(),
            );
        }
    };
    if entry.version != 1 {
        return None;
    }
    let action = ActionIdentity {
        id: entry.id,
        version: entry.version,
    };
    let request = match mode {
        FormMode::Single(field) => Some(FieldIdentity {
            action,
            role: &field.role,
            key: field.key,
        }),
        FormMode::Insert | FormMode::All => None,
    };
    // Do not fall back to a different action, direction, version, or
    // matching label if the Factory declines this exact request.
    let fields = factory_fields(action, request)?;
    if exact_single
        && let FormMode::Single(field) = mode
        && !std::ptr::eq(field, fields[0])
    {
        return None;
    }
    Some(fields)
}
