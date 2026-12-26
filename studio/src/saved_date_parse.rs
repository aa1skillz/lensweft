//! Main Studio saved-field adapter; shared Inspection/Authoring only need Catalog and Insert validation.
use crate::catalog::{Entry, Group, Msg, action_factory, date_parse_v1_fields, form_entry};
use lensweft_catalog::Field;
use lensweft_editor::{Action, Id, Variable};

// Distinct saved-only proxies; neither is a roster entry or an Insert/All mode.
static SAVED_DATE_PARSE_SOURCE: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.parse", Group::Text, false));
static SAVED_DATE_PARSE_FORMAT: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.parse", Group::Text, false));

// Date Format shares the directed Text input editor, not Date Parse semantics.
static SAVED_DATE_FORMAT_PATTERN: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.format", Group::Text, false));

static SAVED_DATE_FORMAT_VALUE: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.format", Group::Text, false));

static SAVED_DATE_PARSE_DESTINATION: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.parse", Group::Text, false));

pub(crate) const DESTINATION_LABEL: Msg = Msg::Source("Date destination", "Mục dữ liệu Date đích");

#[derive(Clone, Copy)]
pub(crate) enum SavedDateParseInput {
    Source,
    Format,
    DateFormatPattern,
    DateFormatValue,
}

impl SavedDateParseInput {
    fn entry(self) -> &'static Entry {
        match self {
            Self::Source => &SAVED_DATE_PARSE_SOURCE,
            Self::Format => &SAVED_DATE_PARSE_FORMAT,
            Self::DateFormatPattern => &SAVED_DATE_FORMAT_PATTERN,
            Self::DateFormatValue => &SAVED_DATE_FORMAT_VALUE,
        }
    }

    pub(crate) fn action_id(self) -> &'static str {
        match self {
            Self::DateFormatPattern | Self::DateFormatValue => "date.format",
            _ => "date.parse",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Source => "text",
            Self::DateFormatValue => "value",
            Self::Format | Self::DateFormatPattern => "format",
        }
    }

    fn field(self, [source, format, _, _]: [&'static Field; 4]) -> &'static Field {
        match self {
            Self::Source | Self::DateFormatValue => source,
            Self::Format | Self::DateFormatPattern => format,
        }
    }
}

pub(crate) fn saved_date_parse_input_field(
    entry: &Entry,
) -> Option<(SavedDateParseInput, &'static Field)> {
    let kind = [
        SavedDateParseInput::Source,
        SavedDateParseInput::Format,
        SavedDateParseInput::DateFormatPattern,
        SavedDateParseInput::DateFormatValue,
    ]
    .into_iter()
    .find(|kind| std::ptr::eq(entry, kind.entry()))?;
    let fields = if kind.action_id() == "date.format" {
        crate::catalog::date_format_v1_fields()?
    } else {
        date_parse_v1_fields()?
    };
    Some((kind, kind.field(fields)))
}

pub(crate) fn saved_date_parse_binding_for_entry(
    action: &Action,
    variables: &[lensweft_editor::Variable],
    entry: &Entry,
) -> Option<&'static Field> {
    let Action::Catalog(node) = action else {
        return None;
    };
    let (kind, field) = saved_date_parse_input_field(entry)?;
    if (action.id(), action.version()) != (kind.action_id(), 1) {
        return None;
    }
    let identity = action_factory::ActionIdentity {
        id: entry.id,
        version: entry.version,
    };
    let projection = action_factory::present(identity).ok()?;
    let fields = if kind.action_id() == "date.format" {
        let fields = projection.date_format_insert_fields()?;
        projection.prepare_date_format_insertion(fields, node.bindings().clone(), variables)?;
        fields
    } else {
        projection.date_parse_insert_fields()?
    };
    if !std::ptr::eq(field, kind.field(fields)) {
        return None;
    }
    if !matches!(kind, SavedDateParseInput::DateFormatValue) {
        projection.validate_opaque_text_input(field, node.bindings(), variables)?;
    }
    Some(field)
}

pub(crate) fn saved_date_parse_binding(
    action: &Action,
    variables: &[lensweft_editor::Variable],
    kind: SavedDateParseInput,
) -> Option<(&'static Entry, &'static Field)> {
    let entry = kind.entry();
    Some((
        entry,
        saved_date_parse_binding_for_entry(action, variables, entry)?,
    ))
}

pub(crate) fn saved_date_parse_format(
    action: &Action,
    variables: &[lensweft_editor::Variable],
) -> Option<(&'static Entry, &'static Field)> {
    saved_date_parse_binding(action, variables, SavedDateParseInput::Format)
}

fn destination_contract() -> Option<(action_factory::ActionPresentation, &'static Field)> {
    let identity = action_factory::ActionIdentity {
        id: "date.parse",
        version: 1,
    };
    let presentation = action_factory::present(identity).ok()?;
    let [_, _, _, field] = presentation.date_parse_insert_fields()?;
    Some((presentation, field))
}

pub(crate) fn saved_date_parse_destination_field(entry: &Entry) -> Option<&'static Field> {
    if !std::ptr::eq(entry, &*SAVED_DATE_PARSE_DESTINATION) {
        return None;
    }
    Some(destination_contract()?.1)
}

pub(crate) fn writable_destination<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    let (presentation, canonical) = destination_contract()?;
    if !std::ptr::eq(field, canonical) {
        return None;
    }
    presentation.selected_writable_destination(field, variables, id)
}

fn current_destination<'a>(
    action: &Action,
    variables: &'a [Variable],
) -> Option<(&'static Field, &'a Variable)> {
    let Action::Catalog(node) = action else {
        return None;
    };
    if (action.id(), action.version()) != ("date.parse", 1) {
        return None;
    }
    let (presentation, field) = destination_contract()?;
    let selected = node.bindings().outputs.get(field.key)?;
    Some((
        field,
        presentation.selected_writable_destination(field, variables, selected)?,
    ))
}

fn has_destination_alternative(field: &Field, variables: &[Variable], selected: &Id) -> bool {
    // The document guarantees unique declaration IDs.
    variables
        .iter()
        .any(|candidate| &candidate.id != selected && candidate.validate_reference(field).is_ok())
}

pub(crate) fn saved_date_parse_destination(
    action: &Action,
    variables: &[Variable],
) -> Option<(&'static Entry, &'static Field)> {
    let (field, selected) = current_destination(action, variables)?;
    has_destination_alternative(field, variables, &selected.id)
        .then_some((&*SAVED_DATE_PARSE_DESTINATION, field))
}

/// Read-only identity of the current Date destination when there is no
/// alternative. This does not offer a chooser, resolve a value, or edit a wire.
pub(crate) fn saved_date_parse_singleton_destination<'a>(
    action: &Action,
    variables: &'a [Variable],
) -> Option<(&'static Field, &'a Variable)> {
    let (field, selected) = current_destination(action, variables)?;
    (!has_destination_alternative(field, variables, &selected.id)).then_some((field, selected))
}
