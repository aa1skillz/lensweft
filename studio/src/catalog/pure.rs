//! Explicit registered Studio forms. Runtime admission is independent.
use super::*;

impl Entry {
    /// Text put together from words and values. It has a form of its own.
    pub(crate) fn composes_text(&self) -> bool {
        let version = lensweft_catalog::TEXT_FORMAT_PIECES_VERSION;
        (self.id, self.version) == (FORMAT_ID, version)
    }

    /// Code of the user. It has a form of its own.
    pub(crate) fn has_script_form(&self) -> bool {
        lensweft_editor::script::is_script_step((self.id, self.version))
    }

    /// One line as in Excel. It has a form of its own.
    pub(crate) fn calculates_value(&self) -> bool {
        (self.id, self.version) == lensweft_editor::formula::FORMULA_STEP
    }

    pub(crate) fn compares_tables(&self) -> bool {
        lensweft_editor::workflow::typed_join::is_compare(self.id, self.version)
    }

    pub(crate) fn has_own_form(&self) -> bool {
        self.composes_text()
            || self.calculates_value()
            || self.has_script_form()
            || self.compares_tables()
    }

    pub(crate) fn typed_pure_form(&self) -> bool {
        let (id, v) = (self.id, self.version);
        self.binding_form
            && (matches!(
                (id, v),
                (
                    "text.case" | "text.length" | "text.compare" | "text.join",
                    1
                ) | (SET_VARIABLE_ID | EXTRACT_JSON_ID, 2)
            ) || lensweft_editor::scalar_ops::ScalarOperation::from_identity(id, v).is_some()
                || lensweft_editor::recipe::find(id, v).is_some()
                || lensweft_catalog::v37_list_fields(id, v).is_some()
                || lensweft_catalog::v37_date_fields(id, v).is_some())
            && registered_entry(id, v).is_some_and(|live| std::ptr::eq(live, self))
    }
}

pub(super) fn v2(id: &'static str, title: Msg) -> Entry {
    Entry {
        version: 2,
        title,
        ..form_entry(id, Group::Data, true)
    }
}

/// A later version with its own name, from its catalog entry.
pub(super) fn version(id: &'static str, version: u32, group: Group) -> Entry {
    let canonical = resolve(id, Some(version)).expect("built-in version");
    Entry {
        version,
        title: title(canonical),
        terms: canonical.aliases,
        ..form_entry(id, group, true)
    }
}
