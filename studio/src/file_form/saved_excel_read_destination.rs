//! The D39 imported Excel Read v1 Table Single. Does not list or execute a reader.
use super::*;
use lensweft_editor::{EXCEL_READ_FILE_ID, excel_read_file_v1_fields};
use std::sync::LazyLock;

static ENTRY: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(EXCEL_READ_FILE_ID, Group::Excel, false));

pub(super) const LABEL: Msg = Msg::Source("Table destination", "Bảng đích");

fn canonical_output() -> Option<&'static Field> {
    let [_, _, _, output] = excel_read_file_v1_fields()?;
    Some(output)
}

pub(super) fn field_for_entry(entry: &Entry) -> Option<&'static Field> {
    std::ptr::eq(entry, &*ENTRY)
        .then(canonical_output)
        .flatten()
}

pub(super) fn writable_destination<'a>(
    field: &Field,
    variables: &'a [Variable],
    id: &Id,
) -> Option<&'a Variable> {
    if !std::ptr::eq(field, canonical_output()?) {
        return None;
    }
    let mut matches = variables.iter().filter(|variable| &variable.id == id);
    let chosen = matches.next()?;
    (matches.next().is_none() && chosen.validate_reference(field).is_ok()).then_some(chosen)
}

pub(super) fn current(draft: &Draft) -> Option<(&'static Field, &Variable)> {
    let Node::Action {
        action: action @ Action::Catalog(node),
        ..
    } = draft.selected_node()?
    else {
        return None;
    };
    if (action.id(), action.version()) != (EXCEL_READ_FILE_ID, 1) {
        return None;
    }
    let output = canonical_output()?;
    let id = node.bindings().outputs.get(output.key)?;
    Some((
        output,
        writable_destination(output, draft.document().variables(), id)?,
    ))
}

pub(super) fn editable(draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
    let (field, current) = current(draft)?;
    let variables = draft.document().variables();
    variables
        .iter()
        .any(|candidate| candidate.id != current.id && candidate.validate_reference(field).is_ok())
        .then_some((&*ENTRY, field))
}

// Private view identities: no roster change, and a field from another action
// cannot enter either Single even when it has the same literal type and key.
static WORKSHEET: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(EXCEL_READ_FILE_ID, Group::Excel, false));
static RANGE: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(EXCEL_READ_FILE_ID, Group::Excel, false));

static PATH: LazyLock<Entry> =
    LazyLock::new(|| crate::catalog::form_entry(EXCEL_READ_FILE_ID, Group::Excel, false));

#[derive(Clone, Copy)]
pub(super) enum SavedInput {
    Worksheet,
    Range,
    Path,
}

impl SavedInput {
    fn entry(self) -> &'static Entry {
        match self {
            Self::Worksheet => &WORKSHEET,
            Self::Range => &RANGE,
            Self::Path => &PATH,
        }
    }

    pub(super) fn for_entry(entry: &Entry) -> Option<Self> {
        [Self::Worksheet, Self::Range, Self::Path]
            .into_iter()
            .find(|input| std::ptr::eq(entry, input.entry()))
    }

    pub(super) fn canonical(self) -> Option<&'static Field> {
        let [path, worksheet, range, _] = excel_read_file_v1_fields()?;
        Some(match self {
            Self::Worksheet => worksheet,
            Self::Range => range,
            Self::Path => path,
        })
    }

    pub(super) fn label(self) -> Msg {
        match self {
            Self::Worksheet => Msg::Source("Worksheet", "Trang tính"),
            Self::Range => Msg::Source("Range", "Vùng"),
            Self::Path => Msg::Source("Workbook path", "Đường dẫn sổ làm việc"),
        }
    }

    pub(super) fn selector(self) -> &'static str {
        match self {
            Self::Worksheet => "edit-excel-read-worksheet",
            Self::Range => "edit-excel-read-range",
            Self::Path => "excel-read-file-saved-path",
        }
    }

    pub(super) fn mode_selector(self) -> &'static str {
        match self {
            Self::Worksheet => "edit-excel-read-worksheet-mode",
            Self::Range => "edit-excel-read-range-mode",
            Self::Path => "excel-read-file-saved-path-mode",
        }
    }

    pub(super) fn slot(self) -> usize {
        match self {
            Self::Worksheet => 1,
            Self::Range => 2,
            Self::Path => 3,
        }
    }

    pub(super) fn population(self, field: &Field, draft: &Draft, value: Option<&Input>) -> bool {
        if self
            .canonical()
            .is_none_or(|canonical| !std::ptr::eq(field, canonical))
        {
            return false;
        }
        match value {
            None => matches!(self, Self::Range),
            Some(Input::Text(text)) if !matches!(self, Self::Path) => {
                !field.required || !text.trim().is_empty()
            }
            Some(Input::FilePath(path)) if matches!(self, Self::Path) => !path.trim().is_empty(),
            Some(Input::Variable(id)) => {
                self.workflow_input(field, draft.document().variables(), id)
                    .is_some()
                    || (matches!(self, Self::Path)
                        && prior_text_picker::saved_excel_read_path(draft, self.entry(), field, id))
            }
            Some(_) => false,
        }
    }

    /// Existing saved-input population rule and exact localized refusal.
    /// Reused by the field-local presentation, never an alternate validator.
    pub(super) fn population_refusal(
        self,
        field: &Field,
        draft: &Draft,
        value: Option<&Input>,
    ) -> Option<Msg> {
        if self.population(field, draft, value) {
            return None;
        }
        Some(
            if field.required && matches!(value, Some(Input::Text(text)) if text.trim().is_empty())
            {
                Msg::Source(
                    "Enter a nonblank worksheet name.",
                    "Nhập tên trang tính không để trống.",
                )
            } else {
                Msg::BindingUnavailable
            },
        )
    }

    pub(super) fn workflow_input<'a>(
        self,
        field: &Field,
        variables: &'a [Variable],
        id: &Id,
    ) -> Option<&'a Variable> {
        if !std::ptr::eq(field, self.canonical()?) {
            return None;
        }
        let mut matches = variables.iter().filter(|variable| &variable.id == id);
        let chosen = matches.next()?;
        (matches.next().is_none() && chosen.validate_reference(field).is_ok()).then_some(chosen)
    }

    pub(super) fn current(self, draft: &Draft) -> Option<(&'static Field, Option<&Input>)> {
        current(draft)?;
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = draft.selected_node()?
        else {
            return None;
        };
        let field = self.canonical()?;
        let value = node.bindings().inputs.get(field.key);
        self.population(field, draft, value)
            .then_some((field, value))
    }

    pub(super) fn editable(self, draft: &Draft) -> Option<(&'static Entry, &'static Field)> {
        let (field, _) = self.current(draft)?;
        Some((self.entry(), field))
    }
}

pub(super) fn input_field_for_entry(entry: &Entry) -> Option<&'static Field> {
    SavedInput::for_entry(entry)?.canonical()
}
