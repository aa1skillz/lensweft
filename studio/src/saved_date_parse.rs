//! Main Studio saved-field adapter; shared Inspection/Authoring only need Catalog and Insert validation.
use crate::catalog::{Entry, Group, Msg, action_factory, date_parse_v1_fields, form_entry};
use lensweft_catalog::Field;
use lensweft_editor::{Action, Id, Variable};

// Distinct saved-only proxies; neither is a roster entry or an Insert/All mode.
static SAVED_DATE_PARSE_SOURCE: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.parse", Group::Text, false));
static SAVED_DATE_PARSE_FORMAT: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.parse", Group::Text, false));

static SAVED_DATE_PARSE_DESTINATION: std::sync::LazyLock<Entry> =
    std::sync::LazyLock::new(|| form_entry("date.parse", Group::Text, false));

pub(crate) const DESTINATION_LABEL: Msg = Msg::Source("Date destination", "Biến Date đích");

#[derive(Clone, Copy)]
pub(crate) enum SavedDateParseInput {
    Source,
    Format,
}

impl SavedDateParseInput {
    fn entry(self) -> &'static Entry {
        match self {
            Self::Source => &SAVED_DATE_PARSE_SOURCE,
            Self::Format => &SAVED_DATE_PARSE_FORMAT,
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Source => "text",
            Self::Format => "format",
        }
    }

    fn field(self, [source, format, _, _]: [&'static Field; 4]) -> &'static Field {
        match self {
            Self::Source => source,
            Self::Format => format,
        }
    }
}

pub(crate) fn saved_date_parse_input_field(
    entry: &Entry,
) -> Option<(SavedDateParseInput, &'static Field)> {
    let kind = [SavedDateParseInput::Source, SavedDateParseInput::Format]
        .into_iter()
        .find(|kind| std::ptr::eq(entry, kind.entry()))?;
    Some((kind, kind.field(date_parse_v1_fields()?)))
}

pub(crate) fn saved_date_parse_binding_for_entry(
    action: &Action,
    variables: &[lensweft_editor::Variable],
    entry: &Entry,
) -> Option<&'static Field> {
    let Action::Catalog(node) = action else {
        return None;
    };
    if (action.id(), action.version()) != ("date.parse", 1) {
        return None;
    }
    let (kind, field) = saved_date_parse_input_field(entry)?;
    let identity = action_factory::ActionIdentity {
        id: entry.id,
        version: entry.version,
    };
    let projection = action_factory::present(identity).ok()?;
    if !std::ptr::eq(field, kind.field(projection.date_parse_insert_fields()?)) {
        return None;
    }
    projection.validate_opaque_text_input(field, node.bindings(), variables)?;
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

pub(crate) fn saved_date_parse_destination(
    action: &Action,
    variables: &[Variable],
) -> Option<(&'static Entry, &'static Field)> {
    let Action::Catalog(node) = action else {
        return None;
    };
    if (action.id(), action.version()) != ("date.parse", 1) {
        return None;
    }
    let (presentation, field) = destination_contract()?;
    let selected = node.bindings().outputs.get(field.key)?;
    presentation.selected_writable_destination(field, variables, selected)?;
    // The document guarantees unique declaration IDs. A lone incumbent
    // remains inert; the saved form cannot add an output or clear this one.
    variables
        .iter()
        .any(|candidate| candidate.id != *selected && candidate.validate_reference(field).is_ok())
        .then_some((&*SAVED_DATE_PARSE_DESTINATION, field))
}
