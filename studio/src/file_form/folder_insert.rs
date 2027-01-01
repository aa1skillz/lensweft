//! Native Studio FolderPath insertion only. Shared Catalog metadata is unchanged.
use crate::catalog::action_factory::{ActionPresentation, CatalogAuthoring};
use lensweft_catalog::Field;
use lensweft_editor::{Action, Bindings, Input, Variable};

impl ActionPresentation {
    pub(super) fn file_mkdir_insert_fields(&self) -> Option<[&'static Field; 2]> {
        if (self.identity.id, self.identity.version) != (crate::catalog::FILE_MKDIR_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(crate::catalog::file_mkdir_authoring_fields()?)
    }

    pub(super) fn prepare_file_mkdir_insertion(
        &self,
        rows: [&Field; 2],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [folder, output] =
            Self::ordered_insert_submission(self.file_mkdir_insert_fields()?, rows)?;
        if let Some(Input::Variable(source)) = bindings.inputs.get(folder.key) {
            self.selected_declared_reference(folder, variables, source)?;
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        // The admitted Editor profile owns literal validation, alias refusal and the wire.
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(super) fn file_list_insert_fields(&self) -> Option<[&'static Field; 3]> {
        if (self.identity.id, self.identity.version) != (crate::catalog::FILE_LIST_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(crate::catalog::file_list_authoring_fields()?)
    }

    /// Restore the original inert File List provider. No listing, evaluation or path resolution.
    pub(super) fn prepare_file_list_insertion(
        &self,
        rows: [&Field; 3],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [folder, pattern, files] =
            Self::ordered_insert_submission(self.file_list_insert_fields()?, rows)?;
        match bindings.inputs.get(folder.key)? {
            Input::FolderPath(raw) if !raw.trim().is_empty() => (),
            Input::Variable(id) => {
                self.selected_declared_reference(folder, variables, id)?;
            }
            _ => return None,
        }
        match bindings.inputs.get(pattern.key) {
            Some(Input::Variable(id)) => {
                self.selected_declared_reference(pattern, variables, id)?;
            }
            Some(Input::Text(_)) | None => (),
            _ => return None,
        }
        self.selected_writable_destination(files, variables, bindings.outputs.get(files.key)?)?;

        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }

    pub(super) fn file_unzip_insert_fields(&self) -> Option<[&'static Field; 4]> {
        if (self.identity.id, self.identity.version) != (crate::catalog::FILE_UNZIP_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(super::file_unzip_authoring_fields()?)
    }

    /// Stage only declarations that still match the exact signed direction and type.
    pub(super) fn prepare_file_unzip_insertion(
        &self,
        rows: [&Field; 4],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [source, destination, _, output] =
            Self::ordered_insert_submission(self.file_unzip_insert_fields()?, rows)?;
        for field in [source, destination] {
            if let Some(Input::Variable(id)) = bindings.inputs.get(field.key) {
                self.selected_declared_reference(field, variables, id)?;
            }
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(self.identity.id, self.identity.version, bindings).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::action_factory::{ActionIdentity, present};
    use lensweft_catalog::{FieldType, Role};
    use lensweft_editor::{Id, Scalar, Scope};

    fn can_write(factory: &ActionPresentation, field: &Field, variables: &[Variable]) -> bool {
        factory.authoring == CatalogAuthoring::BindingFormInsertOnly
            && variables.iter().any(|candidate| {
                candidate.validate_reference(field).is_ok()
                    && factory
                        .selected_writable_destination(field, variables, &candidate.id)
                        .is_some()
            })
    }

    #[test]
    fn folder_products_share_exact_required_destination_with_explicit_apply() {
        let profiles = [
            (
                "system.choose_folder",
                "folder",
                FieldType::FolderPath,
                Scalar::FolderPath,
            ),
            (
                "file.mkdir",
                "folder",
                FieldType::FolderPath,
                Scalar::FolderPath,
            ),
            ("file.list", "files", FieldType::List, Scalar::List),
            ("file.unzip", "files", FieldType::List, Scalar::List),
        ];
        for (id, key, ty, scalar) in profiles {
            let factory = present(ActionIdentity { id, version: 1 }).unwrap();
            let field = factory
                .fields()
                .iter()
                .find(|row| row.identity.key == key && row.identity.role == &Role::Output)
                .unwrap()
                .descriptor;
            assert_eq!(field.ty, ty);
            assert!(field.required);
            let declaration = |id, scope, ty| Variable {
                id: Id::new(id).unwrap(),
                name: "Same caption".into(),
                scope,
                ty,
            };
            let input = declaration("readonly", Scope::Input, scalar);
            let wrong = declaration("wrong", Scope::Output, Scalar::Text);
            let local = declaration("local", Scope::Local, scalar);
            let output = declaration("workflow_out", Scope::Output, scalar);
            let declarations = [input.clone(), wrong.clone(), local.clone(), output.clone()];
            assert!(!can_write(&factory, field, &[]));
            assert!(!can_write(&factory, field, &[input, wrong]));
            assert!(can_write(&factory, field, std::slice::from_ref(&local)));
            assert!(can_write(&factory, field, std::slice::from_ref(&output)));
            // SDK defense for synthetic rosters; persisted workflow IDs already must be unique.
            assert!(!can_write(&factory, field, &[local.clone(), local.clone()]));
            assert!(can_write(&factory, field, &declarations));
            assert!(
                factory
                    .selected_writable_destination(field, &declarations, &local.id)
                    .is_some()
            );
            assert!(
                factory
                    .selected_writable_destination(field, &declarations, &output.id)
                    .is_some()
            );
            assert!(
                factory
                    .selected_writable_destination(
                        field,
                        &declarations,
                        &Id::new("retired").unwrap()
                    )
                    .is_none()
            );
            let detached = Field {
                key,
                role: Role::Output,
                ty,
                required: true,
                choices: lensweft_catalog::Choices::Unspecified,
            };
            assert!(!can_write(&factory, &detached, &declarations));
            if let Some(source) = factory
                .fields()
                .iter()
                .find(|row| row.identity.role == &Role::Input)
            {
                assert!(!can_write(&factory, source.descriptor, &declarations));
            }
            assert!(present(ActionIdentity { id, version: 2 }).is_err());
        }
    }
}
