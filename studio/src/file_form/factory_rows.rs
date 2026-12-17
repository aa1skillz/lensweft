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
        let fields = properties.fields();
        let [source, destination] = fields else {
            return None;
        };
        return Some(vec![source.descriptor, destination.descriptor]);
    }
    // This is a consumer migration gate, not a second catalog. It cannot
    // add a field, binding mode, insertable action, or execution authority.
    let exact_single = match entry.id {
        "text.trim" | "text.replace" | "date.boundary" => false,
        "text.split" | "text.sanitize_filename" | "data.lookup" => true,
        "file.checksum" | "file.read_text" | "file.exists" | "csv.read" => true,
        _ => return None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Filter;
    use lensweft_catalog::{Choices, FieldType, Kind, Role, resolve};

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
        let mut covered = 0;
        for entry in Filter::default().results("") {
            let expected = entry.fields().collect::<Vec<_>>();
            if entry.uses_binding_form() {
                covered += 1;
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
                    let actual = form_fields(entry, mode).unwrap();
                    assert_eq!(actual.len(), expected.len(), "{}", entry.id);
                    assert!(
                        actual
                            .iter()
                            .zip(&expected)
                            .all(|(&a, &b)| std::ptr::eq(a, b))
                    );
                }
                for &field in &expected {
                    let actual = form_fields(entry, FormMode::Single(field)).unwrap();
                    assert_eq!(actual.len(), 1);
                    assert!(std::ptr::eq(actual[0], field));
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
        assert_eq!(covered, 11);
        let dedicated = entry("system.log");
        assert!(dedicated.can_insert() && !dedicated.uses_binding_form());
        assert!(form_fields(dedicated, FormMode::Insert).is_none());
        let view_only = entry("browser.wait");
        assert!(!view_only.can_insert() && !view_only.uses_binding_form());
        assert!(form_fields(view_only, FormMode::All).is_none());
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
