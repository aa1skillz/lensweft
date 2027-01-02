//! Presentation only. The enclosing form owns binding admission, drafts and commands.

pub(crate) mod field;
pub(crate) mod file_stage;
pub(crate) mod save_as;

use lensweft_catalog::{self as catalog, Choices, FieldType, Kind, Role};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Control {
    Date,
    Time,
    DateTime,
    Number,
    Duration,
    Switch,
    Segments,
    Search,
    Comparison,
    Fixed,
    Omitted,
    Unavailable,
    File,
    Folder,
    SheetLocation,
    EarlierResult,
    Credential,
    Script,
    Reference,
    Rows,
    Code,
    TypedValue,
    Key,
    Url,
    Text,
}

/// Layout choice only. A stage never grants authoring or execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Stage {
    Date,
    Amount,
    Compare,
    TextChange,
    Scalar,
    Message,
    PdfPages,
    File,
    Compact,
}

pub(crate) fn stage_for(id: &str, version: u32) -> Stage {
    match (id, version) {
        ("pdf.extract_pages" | "pdf.split", 1) => Stage::PdfPages,
        ("pdf.merge" | "csv.write" | "excel.read_file" | "file.read_text" | "file.exists", 1) => {
            Stage::File
        }
        (
            "text.trim"
            | "text.replace"
            | "text.case"
            | "text.compare"
            | "text.split"
            | "text.sanitize_filename",
            1,
        ) => Stage::TextChange,
        (
            "boolean.and" | "boolean.or" | "boolean.not" | "number.add" | "number.subtract"
            | "number.multiply" | "number.divide" | "number.remainder" | "number.min"
            | "number.max" | "number.abs" | "number.negate" | "number.clamp",
            1,
        ) => Stage::Scalar,
        ("date.add" | "date.boundary" | "date.difference", 1) => Stage::Date,
        ("system.confirm", 2) | ("system.notify" | "system.log", 1) => Stage::Message,
        ("system.wait", 1 | 2) => Stage::Amount,
        ("number.compare" | "date.compare", 1) => Stage::Compare,
        _ => Stage::Compact,
    }
}

/// Resolve the canonical directed input before choosing a presentation.
/// A missing descriptor or output must never become a literal editor.
pub(crate) fn control_for(id: &str, version: u32, role: &Role, key: &str) -> Option<Control> {
    use Control as C;
    use FieldType as T;
    let Kind::Action(action) = &catalog::resolve(id, Some(version)).ok()?.kind else {
        return None;
    };
    let field = action
        .fields
        .iter()
        .find(|f| &f.role == role && f.key == key)?;
    match role {
        Role::Output => return None,
        Role::VariableInput => return Some(C::EarlierResult),
        Role::CredentialInput => return Some(C::Credential),
        Role::Input => {}
    }
    if let Some(values) = catalog::form_input_choices(id, version, key) {
        return Some(match values {
            [] => C::Unavailable,
            [_] => C::Fixed,
            ops if ops == catalog::NUMBER_COMPARE_OPERATORS => C::Comparison,
            _ if (id, version, key) == ("date.boundary", 1, "which") => C::Segments,
            short if short.len() <= 4 && short.iter().all(|s| s.chars().count() <= 10) => {
                C::Segments
            }
            _ => C::Search,
        });
    }
    if field.choices == Choices::Unconfirmed {
        return Some(C::Unavailable);
    }
    Some(match field.ty {
        T::Date => C::Date,
        T::Time => C::Time,
        T::DateTime => C::DateTime,
        T::Duration => C::Duration,
        T::Boolean => C::Switch,
        T::Integer | T::Decimal => C::Number,
        T::FilePath => C::File,
        T::FolderPath => C::Folder,
        T::CredentialRef => C::Credential,
        T::DataTable
        | T::TargetRef
        | T::BrowserSession
        | T::WindowSession
        | T::ExcelSession
        | T::WordSession
        | T::ProcessSession
        | T::ArtifactRef
        | T::ImageMatch => C::EarlierResult,
        T::ScriptRef => C::Script,
        T::List | T::Record => C::Rows,
        T::JSON => match (id, version, key) {
            ("csv.read", 1, "schema") => C::Omitted,
            ("http.request", 1, "body")
            | ("var.set", 3, "formula")
            | ("script.python" | "script.javascript", 2, "script") => C::Code,
            _ => C::Rows,
        },
        T::Any if (id, version, key) == ("date.format", 1, "value") => C::Date,
        T::Any => C::TypedValue,
        T::Null => C::Fixed,
        T::Text => match (id, version, key) {
            ("date.parse", 1, "timezone")
            | ("date.format", 1, "locale")
            | ("csv.write", 1, "delimiter") => C::Omitted,
            ("file.delete", 1, "policy")
            | ("window.state", 1, "state")
            | ("browser.dialog", 1, "decision")
            | ("queue.list_items", 1, "status")
            | ("date.now", 1, "timezone") => C::Unavailable,
            ("excel.set_formula", 1, "formula")
            | ("text.regex", 1, "pattern")
            | ("text.format", 1, "template")
            | ("data.parse_json", 1, "text")
            | ("data.extract_json", 1 | 2, "path") => C::Code,
            ("excel.create_file", 1, "sheet") => C::Text,
            (_, _, "sheet" | "range" | "column" | "cell") if id.starts_with("excel.") => {
                C::SheetLocation
            }
            (_, _, "tab" | "profile" | "queue_id" | "item_id" | "cursor" | "connection") => {
                C::Reference
            }
            (_, _, "url") => C::Url,
            ("browser.press", 1, "key") => C::Key,
            _ => C::Text,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_runtime::{
        csv::Delimiter, file_encoding::FileEncoding, portable_date::V1_DATE_PATTERNS,
    };

    #[test]
    fn stages_are_versioned() {
        assert_eq!(stage_for("text.replace", 1), Stage::TextChange);
        assert_eq!(stage_for("text.trim", 1), Stage::TextChange);
        assert_eq!(stage_for("boolean.and", 1), Stage::Scalar);
        assert_eq!(stage_for("number.divide", 2), Stage::Compact);
        assert_eq!(stage_for("date.add", 1), Stage::Date);
        assert_eq!(stage_for("date.add", 2), Stage::Compact);
        assert_eq!(stage_for("system.wait", 2), Stage::Amount);
        assert_eq!(stage_for("number.compare", 1), Stage::Compare);
        assert_eq!(stage_for("unknown", 1), Stage::Compact);
    }

    #[test]
    fn generated_choices_match_runtime_tokens() {
        for id in ["date.parse", "date.format"] {
            assert_eq!(
                catalog::form_input_choices(id, 1, "format").unwrap(),
                V1_DATE_PATTERNS
            );
        }
        for id in ["csv.read", "file.read_text"] {
            assert_eq!(
                catalog::form_input_choices(id, 1, "encoding").unwrap(),
                FileEncoding::ALL.map(FileEncoding::id)
            );
        }
        assert_eq!(
            catalog::form_input_choices("csv.read", 1, "delimiter").unwrap(),
            Delimiter::ALL.map(Delimiter::id)
        );
    }

    #[test]
    fn every_directed_input_has_a_control_and_the_inventory_matches() {
        let mut rows = Vec::new();
        for entry in catalog::ENTRIES {
            let id = entry.id;
            // Include the additional exact profiles, even those outside generated.rs.
            for version in 1..=3 {
                let Ok(profile) = catalog::resolve(id, Some(version)) else {
                    continue;
                };
                let Kind::Action(action) = &profile.kind else {
                    continue;
                };
                for f in action.fields {
                    let actual = control_for(id, version, &f.role, f.key);
                    if f.role == Role::Output {
                        assert_eq!(actual, None);
                        continue;
                    }
                    let control = actual.unwrap();
                    if control == Control::Text {
                        assert_eq!(f.ty, FieldType::Text);
                        assert_eq!(f.choices, Choices::Unspecified);
                        assert!(catalog::form_input_choices(id, version, f.key).is_none());
                    }
                    if let Some(values) = catalog::form_input_choices(id, version, f.key) {
                        assert_eq!(control == Control::Fixed, values.len() == 1);
                        assert!(matches!(
                            control,
                            Control::Segments
                                | Control::Search
                                | Control::Comparison
                                | Control::Fixed
                        ));
                    }
                    let expected = match f.ty {
                        FieldType::Integer => Control::Number,
                        FieldType::Date => Control::Date,
                        FieldType::Duration => Control::Duration,
                        FieldType::Boolean => Control::Switch,
                        _ => control,
                    };
                    assert_eq!(control, expected, "{id}@{version}.{}", f.key);
                    if version == 1 || id == catalog::SYSTEM_WAIT_ID {
                        rows.push(format!(
                            "| {control:?} | `{id}@{version}` | `{}` | {:?} | {:?} |",
                            f.key, f.role, f.ty
                        ));
                    }
                }
            }
        }
        let inventory = include_str!("../../../docs/architecture/FORM_CONTROLS.md");
        let mut lines = inventory.lines();
        assert!(lines.any(|line| line == "|---|---|---|---|---|"));
        let mut documented: Vec<_> = lines.collect();
        documented.sort_unstable();
        rows.sort_unstable();
        assert_eq!(rows.len(), 403);
        assert_eq!(rows, documented);
        assert_eq!(
            control_for("date.add", 1, &Role::Input, "unit"),
            Some(Control::Fixed)
        );
        assert_eq!(control_for("date.add", 2, &Role::Input, "unit"), None);
        assert_eq!(
            control_for("date.add", 1, &Role::VariableInput, "value"),
            None
        );
    }
}
