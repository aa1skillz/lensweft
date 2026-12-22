//! Fixed, explicit collision tokens for existing inert Insert rows only.
use super::{CHOOSE_FILE_COLLISION, FormMode};
use crate::catalog::{Entry, Msg};
use lensweft_catalog::{FILE_WRITE_TEXT_FAIL_IF_EXISTS, Field, FieldType, Role};
use lensweft_editor::Input;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CollisionChoice {
    Fail,
    FailIfExists,
}

impl CollisionChoice {
    // Index zero is unset: merely opening the form never selects the policy.
    const EXPLICIT: usize = 1;

    pub(super) fn for_field(entry: &Entry, mode: FormMode, field: &Field) -> Option<Self> {
        if !matches!(mode, FormMode::Insert)
            || (&field.role, field.key, &field.ty, field.required)
                != (&Role::Input, "collision", &FieldType::Text, true)
        {
            return None;
        }
        // Const fields can share an address across actions and versions.
        // Reuse the existing exact Registry/profile gates on the owning Entry
        // before checking its unique directed row.
        let policy = if entry.file_write_text_insert() {
            Self::FailIfExists
        } else if entry.file_transfer_insert()
            || entry.rename_insert()
            || entry.file_unzip_insert()
            || entry.csv_write_insert()
            || entry.excel_create_file_insert()
            || entry.file_collection_insert()
            || entry.pdf_pages_insert()
        {
            Self::Fail
        } else {
            return None;
        };
        let mut rows = entry
            .fields()
            .filter(|row| row.role == Role::Input && row.key == "collision");
        let canonical = rows.next()?;
        (rows.next().is_none() && std::ptr::eq(field, canonical)).then_some(policy)
    }

    pub(super) fn label(self, index: usize) -> Msg {
        if index != Self::EXPLICIT {
            return Msg::NotSet;
        }
        match self {
            Self::Fail => Msg::Source("Fail on conflict", "Báo lỗi khi trùng tên"),
            Self::FailIfExists => Msg::Source("Fail if file exists", "Báo lỗi nếu tệp đã tồn tại"),
        }
    }

    pub(super) fn binding(self, index: usize) -> Result<Input, Msg> {
        if index != Self::EXPLICIT {
            return Err(CHOOSE_FILE_COLLISION);
        }
        let token = match self {
            Self::Fail => "fail",
            Self::FailIfExists => FILE_WRITE_TEXT_FAIL_IF_EXISTS,
        };
        Ok(Input::Text(token.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::action_factory::{
        ActionIdentity, CatalogAuthoring, FieldIdentity, present,
    };
    use crate::catalog::{Filter, Group, Locale, form_entry};
    use lensweft_catalog::{Choices, FILE_RENAME_AUTHORING_VERSION, FILE_RENAME_ID, Kind, resolve};

    #[test]
    fn fixed_collision_choice_preserves_exact_tokens_labels_and_never_selects_by_default() {
        for (id, version, token) in [
            ("file.write_text", 1, FILE_WRITE_TEXT_FAIL_IF_EXISTS),
            ("file.copy", 1, "fail"),
            ("file.move", 1, "fail"),
            ("file.rename", 2, "fail"),
            ("file.unzip", 1, "fail"),
            ("csv.write", 1, "fail"),
            ("excel.create_file", 1, "fail"),
            ("file.zip", 1, "fail"),
            ("pdf.merge", 1, "fail"),
            ("pdf.extract_pages", 1, "fail"),
            ("pdf.split", 1, "fail"),
        ] {
            let (en, vi) = if token == FILE_WRITE_TEXT_FAIL_IF_EXISTS {
                ("Fail if file exists", "Báo lỗi nếu tệp đã tồn tại")
            } else {
                ("Fail on conflict", "Báo lỗi khi trùng tên")
            };
            let projection = present(ActionIdentity { id, version }).unwrap();
            assert_eq!(
                projection.authoring,
                CatalogAuthoring::BindingFormInsertOnly
            );
            let result = Filter::default().results(&format!("{id}@{version}"));
            let [entry] = result.as_slice() else {
                panic!("unique canonical Registry entry");
            };
            let mut policies = projection.fields().iter().filter_map(|row| {
                CollisionChoice::for_field(entry, FormMode::Insert, row.descriptor)
                    .map(|policy| (row, policy))
            });
            let (row, policy) = policies.next().unwrap();
            assert!(policies.next().is_none());
            for mode in [FormMode::All, FormMode::Single(row.descriptor)] {
                assert!(CollisionChoice::for_field(entry, mode, row.descriptor).is_none());
            }
            assert_eq!(
                (
                    row.identity.role,
                    row.identity.key,
                    &row.descriptor.ty,
                    row.descriptor.required
                ),
                (&Role::Input, "collision", &FieldType::Text, true)
            );
            assert_eq!(policy.binding(1).unwrap(), Input::Text(token.into()));
            for (locale, expected) in [(Locale::En, en), (Locale::Vi, vi)] {
                assert_eq!(locale.label(policy.label(1)), expected);
                for invalid_index in [0, 2, usize::MAX] {
                    assert_eq!(
                        locale.label(policy.label(invalid_index)),
                        locale.label(Msg::NotSet)
                    );
                    assert_eq!(
                        locale.label(policy.binding(invalid_index).unwrap_err()),
                        locale.label(CHOOSE_FILE_COLLISION)
                    );
                }
            }
        }
        let legacy_id = ActionIdentity {
            id: FILE_RENAME_ID,
            version: 1,
        };
        let rename_id = ActionIdentity {
            id: FILE_RENAME_ID,
            version: FILE_RENAME_AUTHORING_VERSION,
        };
        let Kind::Action(legacy) = &resolve(legacy_id.id, Some(legacy_id.version)).unwrap().kind
        else {
            panic!("original Rename v1 descriptor");
        };
        let legacy_entry = form_entry(FILE_RENAME_ID, Group::File, true);
        assert_eq!((legacy_entry.id, legacy_entry.version), (FILE_RENAME_ID, 1));
        assert!(Filter::default().results("file.rename@1").is_empty());
        assert!(legacy.fields.iter().any(|field| field.key == "collision"));
        assert!(legacy.fields.iter().all(|field| {
            CollisionChoice::for_field(&legacy_entry, FormMode::Insert, field).is_none()
        }));
        let rename_entries = Filter::default().results("file.rename@2");
        let [rename_entry] = rename_entries.as_slice() else {
            panic!("unique Rename v2 Entry");
        };
        let rename = present(rename_id).unwrap();
        let canonical = rename
            .field(FieldIdentity {
                action: rename_id,
                role: &Role::Input,
                key: "collision",
            })
            .unwrap()
            .descriptor;
        assert!(CollisionChoice::for_field(&legacy_entry, FormMode::Insert, canonical).is_none());
        assert_eq!(canonical.choices, Choices::Unconfirmed);
        let detached = Field {
            key: "collision",
            role: Role::Input,
            ty: FieldType::Text,
            required: true,
            choices: Choices::Unconfirmed,
        };
        assert!(CollisionChoice::for_field(rename_entry, FormMode::Insert, &detached).is_none());
        let foreign = ActionIdentity {
            id: "system.choose_folder",
            version: 1,
        };
        let chooser_entries = Filter::default().results("system.choose_folder@1");
        let [chooser_entry] = chooser_entries.as_slice() else {
            panic!("unique Choose Folder Entry");
        };
        let chooser = present(foreign).unwrap();
        assert!(CollisionChoice::for_field(chooser_entry, FormMode::Insert, canonical).is_none());
        let unregistered = form_entry("file.copy", Group::File, true);
        let copy = Filter::default().results("file.copy@1");
        let [copy_entry] = copy.as_slice() else {
            panic!("unique Copy Entry");
        };
        let copy_collision = copy_entry
            .fields()
            .find(|field| field.key == "collision")
            .unwrap();
        assert!(
            CollisionChoice::for_field(&unregistered, FormMode::Insert, copy_collision).is_none()
        );
        assert!(chooser.fields().iter().all(|row| {
            CollisionChoice::for_field(chooser_entry, FormMode::Insert, row.descriptor).is_none()
                && CollisionChoice::for_field(rename_entry, FormMode::Insert, row.descriptor)
                    .is_none()
        }));
    }
}
