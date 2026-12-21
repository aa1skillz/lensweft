//! Inert directed editing of an already-authored Rename v2 step. No path access.
use super::*;

const SOURCE_INVALID: Msg = Msg::Source(
    "Enter a nonblank FilePath of at most 1024 UTF-8 bytes.",
    "Nhập FilePath không để trống và dài tối đa 1024 byte UTF-8.",
);
const NAME_INVALID: Msg = Msg::Source(
    "Enter a nonblank file name of at most 255 UTF-8 bytes, without path separators or control characters.",
    "Nhập tên tệp không để trống, tối đa 255 byte UTF-8, không có dấu phân cách đường dẫn hay ký tự điều khiển.",
);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RowKind {
    Source,
    Name,
    Result,
}

impl RowKind {
    pub(super) fn for_field(entry: &Entry, field: &Field) -> Option<Self> {
        if !entry.rename_insert() {
            return None;
        }
        let [source, name, _, result] = crate::catalog::rename_v2_fields()?;
        [
            (source, Self::Source),
            (name, Self::Name),
            (result, Self::Result),
        ]
        .into_iter()
        .find_map(|(canonical, kind)| std::ptr::eq(canonical, field).then_some(kind))
    }

    fn opener(self) -> &'static str {
        match self {
            Self::Source => "file-rename-saved-edit-source",
            Self::Name => "file-rename-saved-edit-name",
            Self::Result => "file-rename-saved-edit-destination",
        }
    }
}

struct Current<'a> {
    bindings: &'a Bindings,
    variables: &'a [Variable],
    source: &'static Field,
    result: &'static Field,
    destination: &'a Variable,
}

/// Resolve the Properties-only Rename v2 route. Do not offer generic Edit All.
fn saved_rename_entry(action: &Action) -> Option<&'static Entry> {
    crate::catalog::registered_entry(action.id(), action.version())
        .filter(|entry| entry.rename_insert())
}

fn current<'a>(draft: &'a Draft, entry: &Entry) -> Option<Current<'a>> {
    let Node::Action {
        action: action @ Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if !saved_rename_entry(action).is_some_and(|saved| std::ptr::eq(saved, entry)) {
        return None;
    }
    let [source, name, _, result] = crate::catalog::rename_v2_fields()?;
    let factory = present(ActionIdentity {
        id: entry.id,
        version: entry.version,
    })
    .ok()?;
    let variables = draft.document().variables();
    let bindings = node.bindings();
    let destination = factory.selected_writable_destination(
        result,
        variables,
        bindings.outputs.get(result.key)?,
    )?;
    match bindings.inputs.get(source.key)? {
        Input::FilePath(_) => {}
        Input::Variable(id) if id != &destination.id => {
            factory.selected_declared_reference(source, variables, id)?;
        }
        _ => return None,
    }
    if !matches!(bindings.inputs.get(name.key), Some(Input::Text(_))) {
        return None;
    }
    Some(Current {
        bindings,
        variables,
        source,
        result,
        destination,
    })
}

fn eligible_choices(saved: &Current<'_>, entry: &Entry, field: &Field, id: &Id) -> bool {
    let Ok(factory) = present(ActionIdentity {
        id: entry.id,
        version: entry.version,
    }) else {
        return false;
    };
    match RowKind::for_field(entry, field) {
        Some(RowKind::Source) => {
            id != &saved.destination.id
                && factory
                    .selected_declared_reference(field, saved.variables, id)
                    .is_some()
        }
        Some(RowKind::Result) => {
            !matches!(saved.bindings.inputs.get(saved.source.key), Some(Input::Variable(source)) if source == id)
                && factory
                    .selected_writable_destination(field, saved.variables, id)
                    .is_some()
        }
        _ => false,
    }
}

pub(super) fn choice_allowed(draft: &Draft, entry: &Entry, field: &Field, id: &Id) -> bool {
    current(draft, entry).is_some_and(|saved| eligible_choices(&saved, entry, field, id))
}

pub(super) fn editable(draft: &Draft, entry: &Entry, field: &Field) -> bool {
    let Some(kind) = RowKind::for_field(entry, field) else {
        return false;
    };
    let Some(saved) = current(draft, entry) else {
        return false;
    };
    kind != RowKind::Result
        || saved.variables.iter().any(|variable| {
            variable.id != saved.destination.id
                && eligible_choices(&saved, entry, field, &variable.id)
        })
}

pub(super) fn validate_change(
    draft: &Draft,
    entry: &Entry,
    field: &Field,
    change: &Change,
) -> Result<(), Msg> {
    let saved = current(draft, entry).ok_or(Msg::FormStale)?;
    let mut candidate = saved.bindings.clone();
    let error = match (RowKind::for_field(entry, field), change) {
        (
            Some(RowKind::Source),
            Change::Input {
                key,
                value: Some(value),
            },
        ) if key == field.key => {
            match value {
                Input::FilePath(_) => {}
                Input::Variable(id) if eligible_choices(&saved, entry, field, id) => {}
                _ => return Err(Msg::BindingUnavailable),
            }
            candidate.inputs.insert(key.clone(), value.clone());
            SOURCE_INVALID
        }
        (
            Some(RowKind::Name),
            Change::Input {
                key,
                value: Some(value @ Input::Text(_)),
            },
        ) if key == field.key => {
            candidate.inputs.insert(key.clone(), value.clone());
            NAME_INVALID
        }
        (
            Some(RowKind::Result),
            Change::Output {
                key,
                value: Some(id),
            },
        ) if key == field.key && eligible_choices(&saved, entry, field, id) => {
            candidate.outputs.insert(key.clone(), id.clone());
            Msg::BindingUnavailable
        }
        _ => return Err(Msg::BindingUnavailable),
    };
    // Canonical validation owns the UTF-8 limits, basename grammar and fail policy;
    // the real Draft transaction below additionally checks scope and saved size.
    Action::catalog(entry.id, entry.version, candidate)
        .map(|_| ())
        .map_err(|_| error)
}

impl Studio {
    pub(in crate::studio) fn saved_rename_properties(
        &self,
        draft: &Draft,
        action: &Action,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let entry = saved_rename_entry(action)?;
        let saved = current(draft, entry)?;
        let [source, name, _, result] = crate::catalog::rename_v2_fields()?;
        let names = name_counts(saved.variables);
        let destination = variable_label(saved.destination, &names);
        let caption = binding_choice_label(
            label(saved.result, self.locale),
            &destination,
            binding_relationship(saved.destination, saved.result, self.locale),
        );
        let mut panel = div().flex().flex_col().gap_2().child(Self::property_value(
            execution_status(action, self.locale),
            theme,
        ));
        for (slot, (field, kind)) in [
            (source, RowKind::Source),
            (name, RowKind::Name),
            (result, RowKind::Result),
        ]
        .into_iter()
        .enumerate()
        {
            if kind == RowKind::Result {
                panel = panel.child(
                    Self::property_value(&caption, theme)
                        .debug_selector(|| "file-rename-saved-destination-passive".into()),
                );
            } else {
                let mode = match saved.bindings.inputs.get(field.key)? {
                    Input::Variable(_) => Msg::EaModeVariable,
                    _ => Msg::EaModeValue,
                };
                let mode_caption =
                    binding_choice_label(label(field, self.locale), self.locale.label(mode), None);
                panel = panel.child(Self::property_value(&mode_caption, theme));
            }
            if editable(draft, entry, field) {
                panel = panel.children(self.pinned_saved_field_button(
                    draft,
                    (entry, field),
                    kind.opener(),
                    slot,
                    theme,
                    cx,
                ));
            }
        }
        Some(panel.into_any_element())
    }
}
