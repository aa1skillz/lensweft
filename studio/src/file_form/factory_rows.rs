//! Canonical row selection for existing Studio BindingForms only.
use super::{Entry, Field, FormMode};
use crate::catalog::action_factory::{ActionIdentity, CatalogAuthoring, FieldIdentity, present};
use lensweft_catalog::{Choices, FieldType, Role};
use lensweft_editor::{Action, Input};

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
    if entry.http_get() {
        return match mode {
            FormMode::Insert | FormMode::All => factory_fields(
                ActionIdentity {
                    id: entry.id,
                    version: entry.version,
                },
                None,
            ),
            // The server and connection must be validated and saved together.
            FormMode::Single(_) => None,
        };
    }
    if let Some((_, field)) = crate::saved_date_parse::saved_date_parse_input_field(entry) {
        return matches!(mode, FormMode::Single(requested) if std::ptr::eq(field, requested))
            .then_some(vec![field]);
    }
    if entry.browser_insert() {
        let identity = ActionIdentity {
            id: entry.id,
            version: entry.version,
        };
        let properties = present(identity).ok()?;
        let fields = properties.browser_insert_fields()?;
        return match mode {
            FormMode::Insert | FormMode::All => Some(fields),
            FormMode::Single(requested) => fields
                .into_iter()
                .find(|field| std::ptr::eq(*field, requested))
                .map(|field| vec![field]),
        };
    }
    if entry.factory_insert_only() {
        if !matches!(mode, FormMode::Insert) {
            return None;
        }
        let identity = ActionIdentity {
            id: entry.id,
            version: entry.version,
        };
        let properties = present(identity).ok()?;
        if properties.identity != identity
            || properties.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        if entry.clipboard_read_insert() {
            return Some(vec![properties.clipboard_read_insert_field()?]);
        }
        if entry.clipboard_write_insert() {
            return Some(vec![properties.clipboard_write_insert_field()?]);
        }
        if entry.choose_folder_insert() {
            return Some(properties.choose_folder_insert_fields()?.to_vec());
        }
        if entry.choose_file_insert() {
            return Some(properties.choose_file_insert_fields()?.to_vec());
        }
        if entry.system_session_insert() {
            return Some(properties.system_session_insert_fields()?.to_vec());
        }
        if entry.set_variable_text_insert() {
            return Some(properties.set_variable_text_insert_fields()?.to_vec());
        }
        if entry.excel_session_insert() {
            return Some(properties.excel_session_insert_fields()?.iter().collect());
        }
        if entry.excel_read_file_insert() {
            return Some(properties.excel_read_file_insert_fields()?.to_vec());
        }
        if entry.excel_create_file_insert() {
            return Some(properties.excel_create_file_insert_fields()?.to_vec());
        }
        if entry.file_info_insert() {
            return Some(properties.file_info_insert_fields()?.to_vec());
        }
        if entry.file_transfer_insert() {
            return Some(properties.file_transfer_insert_fields()?.to_vec());
        }
        if entry.csv_write_insert() {
            return Some(properties.csv_write_insert_fields()?.to_vec());
        }
        if entry.file_write_text_insert() {
            return Some(properties.file_write_text_insert_fields()?.to_vec());
        }
        if entry.file_mkdir_insert() {
            return Some(properties.file_mkdir_insert_fields()?.to_vec());
        }
        if entry.file_list_insert() {
            return Some(properties.file_list_insert_fields()?.to_vec());
        }
        if entry.file_unzip_insert() {
            return Some(properties.file_unzip_insert_fields()?.to_vec());
        }
        if entry.extract_json_insert() {
            return Some(properties.extract_json_insert_fields()?.to_vec());
        }
        if entry.file_collection_insert() {
            return Some(properties.file_collection_insert_fields()?.to_vec());
        }
        if entry.pdf_pages_insert() {
            return Some(properties.pdf_pages_insert_fields()?.to_vec());
        }
        if entry.rename_insert() {
            return Some(properties.rename_insert_fields()?.to_vec());
        }
        if entry.wait_v2_insert() {
            return Some(properties.wait_v2_insert_fields()?.to_vec());
        }
        if entry.request_input_insert() {
            return Some(properties.request_input_insert_fields()?.to_vec());
        }
        if entry.confirm_insert() {
            return Some(properties.confirm_insert_fields()?.to_vec());
        }
        if entry.date_add_insert() {
            return Some(properties.date_add_insert_fields()?.to_vec());
        }
        if entry.date_format_insert() {
            return Some(properties.date_format_insert_fields()?.to_vec());
        }
        if (identity.id, identity.version) == ("date.parse", 1) {
            return Some(properties.date_parse_insert_fields()?.to_vec());
        }
        if (identity.id, identity.version) == ("data.map_columns", 1) {
            return Some(properties.map_columns_insert_fields()?.to_vec());
        }
        if (identity.id, identity.version) == (crate::catalog::FORMAT_ID, 1) {
            return Some(properties.format_insert_fields()?.to_vec());
        }
        if (identity.id, identity.version) == (crate::catalog::REGEX_ID, 1) {
            return Some(properties.regex_insert_fields()?.to_vec());
        }
        let fields = properties.fields();
        let [first, second] = fields else {
            return None;
        };
        return Some(vec![first.descriptor, second.descriptor]);
    }
    // This is a consumer migration gate, not a second catalog. It cannot
    // add a field, binding mode, insertable action, or execution authority.
    let exact_single = match entry.id {
        _ if entry.typed_pure_form() => true,
        "text.trim" | "text.replace" | "date.boundary" => false,
        "text.split" | "text.sanitize_filename" | "data.lookup" => true,
        "file.checksum" | "file.read_text" | "file.exists" | "csv.read" => true,
        _ => return None,
    };
    if entry.version != 1 && !entry.typed_pure_form() {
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

/// Existing Single/Edit only: permit a no-op on an identical saved blank
/// path. This never grants a new blank literal, edits a variable ID, or routes
/// a different action or directed field through the FilePath policy.
pub(super) fn retains_legacy_file_path(
    entry: &Entry,
    field: &Field,
    action: &Action,
    raw: &str,
) -> bool {
    let Action::Catalog(step) = action else {
        return false;
    };
    matches!(
        (entry.id, entry.version),
        ("file.read_text" | "file.checksum" | "file.exists", 1)
    ) && (action.id(), action.version()) == (entry.id, entry.version)
        && field.role == Role::Input
        && field.key == "path"
        && field.ty == FieldType::FilePath
        && field.required
        && field.choices == Choices::Unspecified
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
        && raw.trim().is_empty()
        && matches!(step.bindings().inputs.get("path"), Some(Input::FilePath(saved)) if saved == raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Filter;
    use lensweft_catalog::{Kind, resolve};

    fn entry(id: &str) -> &'static Entry {
        Filter::default()
            .results(id)
            .into_iter()
            .find(|entry| entry.id == id && entry.version == 1)
            .unwrap()
    }

    fn canonical_field(id: &str, role: Role, key: &str) -> &'static Field {
        let descriptor = resolve(id, Some(1)).unwrap();
        let Kind::Action(action) = &descriptor.kind else {
            panic!("expected exact v1 Action");
        };
        action
            .fields
            .iter()
            .find(|field| field.role == role && field.key == key)
            .unwrap()
    }

    #[test]
    fn legacy_single_file_path_noop_requires_the_same_typed_inert_incumbent() {
        use lensweft_editor::{Bindings, Id};
        let blank = "  \u{2003} ";
        let detached = Field {
            role: Role::Input,
            key: "path",
            ty: FieldType::FilePath,
            required: true,
            choices: Choices::Unspecified,
        };
        for (id, output) in [
            ("file.checksum", "sha256"),
            ("file.read_text", "text"),
            ("file.exists", "exists"),
        ] {
            let entry = entry(id);
            let path = canonical_field(id, Role::Input, "path");
            let destination = canonical_field(id, Role::Output, output);
            let build = |input| {
                Action::catalog(
                    id,
                    1,
                    Bindings {
                        inputs: [("path".into(), input)].into(),
                        outputs: [(output.into(), Id::new("saved_output").unwrap())].into(),
                    },
                )
                .unwrap()
            };
            let saved = build(Input::FilePath(blank.into()));
            assert!(retains_legacy_file_path(entry, path, &saved, blank));
            assert!(!retains_legacy_file_path(entry, path, &saved, " "));
            assert!(!retains_legacy_file_path(entry, path, &saved, "  real  "));
            assert!(!retains_legacy_file_path(entry, destination, &saved, blank));
            assert!(!retains_legacy_file_path(entry, &detached, &saved, blank));
            assert!(!retains_legacy_file_path(
                entry,
                canonical_field("csv.read", Role::Input, "path"),
                &saved,
                blank,
            ));
            let reference = build(Input::Variable(Id::new("path_b").unwrap()));
            assert!(!retains_legacy_file_path(entry, path, &reference, blank));
            let other = build(Input::FilePath("  inert/e\u{301}  ".into()));
            assert!(!retains_legacy_file_path(entry, path, &other, blank));
        }
        for (id, output) in [("csv.read", "table"), ("file.info", "info")] {
            let outside = Action::catalog(
                id,
                1,
                Bindings {
                    inputs: [("path".into(), Input::FilePath(blank.into()))].into(),
                    outputs: [(output.into(), Id::new("saved_output").unwrap())].into(),
                },
            )
            .unwrap();
            let field = canonical_field(id, Role::Input, "path");
            if id == "csv.read" {
                assert!(!retains_legacy_file_path(entry(id), field, &outside, blank));
            } else {
                // File Info is known to Editor but has no Studio binding form on this floor.
                assert!(crate::catalog::binding_entry(&outside).is_none());
            }
            assert!(!retains_legacy_file_path(
                entry("file.read_text"),
                canonical_field("file.read_text", Role::Input, "path"),
                &outside,
                blank,
            ));
        }
    }

    #[test]
    fn file_and_csv_factory_preserves_all_existing_directed_rows_and_bulk_order() {
        use FieldType::{Boolean, DataTable, FilePath, Text};
        use Role::{Input, Output};
        type Shape = (&'static Role, &'static str, &'static FieldType, bool);
        let supported: [(&str, &[Shape]); 4] = [
            (
                "file.checksum",
                &[
                    (&Input, "path", &FilePath, true),
                    (&Output, "sha256", &Text, true),
                ],
            ),
            (
                "file.read_text",
                &[
                    (&Input, "path", &FilePath, true),
                    (&Input, "encoding", &Text, false),
                    (&Output, "text", &Text, true),
                ],
            ),
            (
                "file.exists",
                &[
                    (&Input, "path", &FilePath, true),
                    (&Output, "exists", &Boolean, true),
                ],
            ),
            (
                "csv.read",
                &[
                    (&Input, "path", &FilePath, true),
                    (&Input, "delimiter", &Text, false),
                    (&Input, "encoding", &Text, false),
                    (&Output, "table", &DataTable, true),
                ],
            ),
        ];
        for (id, expected) in supported {
            let entry = entry(id);
            let legacy = entry.fields().collect::<Vec<_>>();
            let shape = legacy
                .iter()
                .map(|row| (&row.role, row.key, &row.ty, row.required))
                .collect::<Vec<_>>();
            assert_eq!(shape.as_slice(), expected, "{id}");
            assert!(legacy.iter().all(|row| row.choices == Choices::Unspecified));
            for &field in &legacy {
                let exact = form_fields(entry, FormMode::Single(field)).unwrap();
                assert_eq!(exact.len(), 1, "{id} must project a Single row");
                assert!(std::ptr::eq(exact[0], field));
            }
            let projected = factory_fields(ActionIdentity { id, version: 1 }, None).unwrap();
            assert_eq!(projected.len(), legacy.len());
            assert!(
                projected
                    .iter()
                    .zip(&legacy)
                    .all(|(&a, &b)| std::ptr::eq(a, b))
            );
            for mode in [FormMode::Insert, FormMode::All] {
                let fields = form_fields(entry, mode).unwrap();
                assert_eq!(fields.len(), legacy.len());
                assert!(
                    fields
                        .iter()
                        .zip(&legacy)
                        .all(|(&a, &b)| std::ptr::eq(a, b))
                );
            }
        }
    }

    #[test]
    fn file_and_csv_single_refuse_foreign_detached_hidden_and_stale_rows() {
        let file_ids = ["file.checksum", "file.read_text", "file.exists", "csv.read"];
        for (index, id) in file_ids.iter().copied().enumerate() {
            let current = entry(id);
            let other_id = file_ids[(index + 1) % file_ids.len()];
            let foreign = canonical_field(other_id, Role::Input, "path");
            let own = canonical_field(id, Role::Input, "path");
            assert_eq!(
                (&foreign.role, foreign.key, &foreign.ty),
                (&own.role, own.key, &own.ty)
            );
            assert!(!std::ptr::eq(foreign, own));
            assert!(
                form_fields(current, FormMode::Single(foreign)).is_none(),
                "{id} accepted {other_id}'s path"
            );
            assert!(factory_fields(ActionIdentity { id, version: 2 }, None).is_none());
        }
        assert!(
            factory_fields(
                ActionIdentity {
                    id: "csv.write",
                    version: 1
                },
                None
            )
            .is_none()
        );
        let csv = entry("csv.read");
        let fake: &'static Field = Box::leak(Box::new(Field {
            key: "delimiter",
            role: Role::Input,
            ty: FieldType::Text,
            required: false,
            choices: Choices::Unspecified,
        }));
        for rejected in [
            fake,
            canonical_field("csv.write", Role::Input, "delimiter"),
            canonical_field("csv.write", Role::Input, "table"),
            canonical_field("csv.read", Role::Input, "schema"),
        ] {
            assert!(form_fields(csv, FormMode::Single(rejected)).is_none());
        }
    }

    #[test]
    fn canonical_router_covers_authorable_entries_but_refuses_dedicated_and_view_only() {
        let mut covered = Vec::new();
        for entry in Filter::default().results("") {
            let expected = entry.fields().collect::<Vec<_>>();
            // Its fields are the user's own, so it has a form of its own.
            if entry.has_script_form() || entry.calculates_value() {
                for mode in [FormMode::Insert, FormMode::All] {
                    assert!(form_fields(entry, mode).is_none());
                }
                continue;
            }
            if entry.uses_binding_form() {
                covered.push((entry.id, entry.version));
                assert!(!expected.is_empty());
                if entry.factory_insert_only() {
                    let actual = form_fields(entry, FormMode::Insert).unwrap();
                    assert_eq!(actual.len(), expected.len(), "{}", entry.id);
                    assert!(
                        actual
                            .iter()
                            .zip(&expected)
                            .all(|(&a, &b)| std::ptr::eq(a, b))
                    );
                    assert!(form_fields(entry, FormMode::All).is_none());
                    for &field in &expected {
                        assert!(form_fields(entry, FormMode::Single(field)).is_none());
                    }
                    continue;
                }
                for mode in [FormMode::Insert, FormMode::All] {
                    let actual = form_fields(entry, mode)
                        .unwrap_or_else(|| panic!("{} has no form", entry.id));
                    assert_eq!(actual.len(), expected.len(), "{}", entry.id);
                    assert!(
                        actual
                            .iter()
                            .zip(&expected)
                            .all(|(&a, &b)| std::ptr::eq(a, b))
                    );
                }
                for &field in &expected {
                    let actual = form_fields(entry, FormMode::Single(field));
                    if entry.http_get() {
                        assert!(actual.is_none());
                    } else {
                        let actual = actual.unwrap();
                        assert_eq!(actual.len(), 1);
                        assert!(std::ptr::eq(actual[0], field));
                    }
                }
            } else {
                for mode in [FormMode::Insert, FormMode::All] {
                    assert!(
                        form_fields(entry, mode).is_none(),
                        "{} entered BindingForm",
                        entry.id
                    );
                }
                for &field in &expected {
                    assert!(form_fields(entry, FormMode::Single(field)).is_none());
                }
            }
        }
        // Keep the routed census pinned to reviewed action identities, not the
        // registry under test or a count that a swapped registration can satisfy.
        let expected_identities = [
            ("queue.raise_business", 1),
            ("system.environment", 1),
            ("system.notify", 1),
            ("system.confirm", 2),
            (
                crate::catalog::SYSTEM_REQUEST_INPUT_ID,
                crate::catalog::SYSTEM_REQUEST_INPUT_VERSION,
            ),
            (
                lensweft_catalog::SYSTEM_WAIT_ID,
                lensweft_catalog::SYSTEM_WAIT_MILLISECONDS_VERSION,
            ),
            (crate::catalog::SYSTEM_SESSION_ID, 1),
            (crate::catalog::SYSTEM_CHOOSE_FILE_ID, 1),
            (crate::catalog::SYSTEM_CHOOSE_FOLDER_ID, 1),
            (crate::catalog::BROWSER_LAUNCH_ID, 1),
            (crate::catalog::BROWSER_WAIT_ID, 1),
            (crate::catalog::BROWSER_GET_TEXT_ID, 1),
            (crate::catalog::BROWSER_EXTRACT_TABLE_ID, 1),
            (crate::catalog::BROWSER_CLOSE_ID, 1),
            (crate::catalog::BROWSER_NAVIGATE_ID, 1),
            ("file.checksum", 1),
            ("file.read_text", 1),
            ("file.exists", 1),
            (crate::catalog::FILE_INFO_ID, 1),
            (crate::catalog::FILE_WRITE_TEXT_ID, 1),
            ("file.rename", 2),
            ("file.zip", 1),
            ("file.copy", 1),
            ("file.move", 1),
            ("file.mkdir", 1),
            ("file.list", 1),
            ("file.unzip", 1),
            ("csv.read", 1),
            ("csv.write", 1),
            ("excel.create_file", 1),
            ("excel.read_file", 1),
            ("excel.create", 1),
            ("excel.read_range", 1),
            ("excel.close", 1),
            ("pdf.extract_pages", 1),
            ("pdf.split", 1),
            ("pdf.merge", 1),
            ("text.replace", 1),
            ("text.sanitize_filename", 1),
            ("text.split", 1),
            ("text.trim", 1),
            ("date.add", 1),
            ("date.boundary", 1),
            ("date.parse", 1),
            ("date.format", 1),
            ("text.format", 2),
            ("text.format", 1),
            ("text.regex", 1),
            ("text.case", 1),
            ("text.length", 1),
            ("text.compare", 1),
            ("text.join", 1),
            ("text.substring", 1),
            ("text.index_of", 1),
            ("text.repeat", 1),
            ("text.pad", 1),
            ("text.count", 1),
            ("date.difference", 1),
            (lensweft_catalog::DATE_NOW_ID, 2),
            ("date.compare", 1),
            ("date.weekday", 1),
            ("date.components", 1),
            (crate::catalog::SET_VARIABLE_ID, 1),
            (crate::catalog::SET_VARIABLE_ID, 2),
            ("boolean.and", 1),
            ("boolean.not", 1),
            ("boolean.or", 1),
            ("number.add", 1),
            ("number.compare", 1),
            ("number.divide", 1),
            ("number.multiply", 1),
            ("number.subtract", 1),
            ("number.remainder", 1),
            ("number.abs", 1),
            ("number.min", 1),
            ("number.max", 1),
            ("number.negate", 1),
            ("number.clamp", 1),
            ("list.length", 1),
            ("list.get", 1),
            ("list.contains", 1),
            ("list.slice", 1),
            ("list.reverse", 1),
            (
                lensweft_catalog::HTTP_REQUEST_ID,
                lensweft_catalog::HTTP_GET_VERSION,
            ),
            (
                lensweft_catalog::HTTP_REQUEST_ID,
                lensweft_catalog::HTTP_TABLE_VERSION,
            ),
            ("data.map_columns", 1),
            ("data.lookup", 1),
            ("data.parse_json", 1),
            ("data.extract_json", 1),
            ("data.extract_json", 2),
            (crate::catalog::CLIPBOARD_READ_ID, 1),
            (crate::catalog::CLIPBOARD_WRITE_ID, 1),
        ];
        assert_eq!(covered.len(), expected_identities.len());
        assert_eq!(
            covered
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            expected_identities.len()
        );
        assert_eq!(covered.as_slice(), expected_identities.as_slice());
        let dedicated = entry("system.log");
        assert!(dedicated.can_insert() && !dedicated.uses_binding_form());
        assert!(form_fields(dedicated, FormMode::Insert).is_none());
        let browser = entry("browser.wait");
        assert!(browser.can_insert() && browser.uses_binding_form());
        assert!(form_fields(browser, FormMode::Insert).is_some());
    }

    #[test]
    fn canonical_router_keeps_the_three_existing_semantic_single_policies() {
        use Choices::{Known, Unspecified};
        use Role::{Input, Output};
        for (id, role, key, choices) in [
            ("text.trim", Input, "text", Unspecified),
            ("text.replace", Output, "text", Unspecified),
            (
                "date.boundary",
                Input,
                "which",
                Known(&["start_of_month", "end_of_month"]),
            ),
        ] {
            let detached: &'static Field = Box::leak(Box::new(Field {
                key,
                role,
                ty: FieldType::Text,
                required: true,
                choices,
            }));
            let canonical = entry(id)
                .fields()
                .find(|row| row.key == key && row.role == detached.role)
                .unwrap();
            assert!(std::ptr::eq(
                form_fields(entry(id), FormMode::Single(detached)).unwrap()[0],
                canonical
            ));
        }
    }
}

#[cfg(test)]
#[test]
fn parse_json_insert_projection_refuses_all_single_and_generic_selection() {
    use crate::catalog::Filter;
    use lensweft_catalog::{FieldType, Role};
    let entry = Filter::default().results("data.parse_json")[0];
    let rows = form_fields(entry, FormMode::Insert).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (&rows[0].role, rows[0].key, &rows[0].ty),
        (&Role::Input, "text", &FieldType::Text)
    );
    assert_eq!(
        (&rows[1].role, rows[1].key, &rows[1].ty),
        (&Role::Output, "value", &FieldType::JSON)
    );
    assert!(
        entry
            .fields()
            .zip(&rows)
            .all(|(canonical, row)| std::ptr::eq(canonical, *row))
    );
    assert!(form_fields(entry, FormMode::All).is_none());
    assert!(form_fields(entry, FormMode::Single(rows[0])).is_none());
    assert!(form_fields(entry, FormMode::Single(rows[1])).is_none());
    let identity = ActionIdentity {
        id: entry.id,
        version: entry.version,
    };
    assert!(factory_fields(identity, None).is_none());
    assert!(
        factory_fields(
            identity,
            Some(FieldIdentity {
                action: identity,
                role: &rows[0].role,
                key: rows[0].key
            })
        )
        .is_none()
    );
}

#[cfg(test)]
#[test]
fn file_info_factory_only_offers_canonical_insert_path_and_record() {
    use crate::catalog::Filter;
    use lensweft_catalog::{FieldType, Role};
    let entry = Filter::default().results("file.info")[0];
    let rows = form_fields(entry, FormMode::Insert).unwrap();
    assert!(rows.iter().map(|row| (&row.role, row.key, &row.ty)).eq([
        (&Role::Input, "path", &FieldType::FilePath),
        (&Role::Output, "info", &FieldType::Record),
    ]));
    assert!(
        entry
            .fields()
            .zip(&rows)
            .all(|(canonical, projected)| std::ptr::eq(canonical, *projected))
    );
    let action = ActionIdentity {
        id: entry.id,
        version: entry.version,
    };
    assert!(factory_fields(action, None).is_none());
    assert!(form_fields(entry, FormMode::All).is_none());
    assert!(
        rows.iter()
            .all(|field| form_fields(entry, FormMode::Single(field)).is_none())
    );
}
