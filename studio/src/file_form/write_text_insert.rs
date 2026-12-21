//! Native authoring only. Delegates exact literal and alias rules to the Editor.
use crate::catalog::action_factory::{ActionPresentation, CatalogAuthoring};
use crate::catalog::{FILE_WRITE_TEXT_ID, file_write_text_authoring_fields};
use lensweft_catalog::Field;
use lensweft_editor::{Action, Bindings, Input, Variable};

pub(super) fn collision_field(field: &Field) -> bool {
    file_write_text_authoring_fields()
        .is_some_and(|[_, _, collision, _, _]| std::ptr::eq(collision, field))
}

impl ActionPresentation {
    pub(super) fn file_write_text_insert_fields(&self) -> Option<[&'static Field; 5]> {
        if (self.identity.id, self.identity.version) != (FILE_WRITE_TEXT_ID, 1)
            || self.authoring != CatalogAuthoring::BindingFormInsertOnly
        {
            return None;
        }
        self.ordered_insert_projection(file_write_text_authoring_fields()?)
    }

    pub(super) fn prepare_file_write_text_insertion(
        &self,
        rows: [&Field; 5],
        bindings: Bindings,
        variables: &[Variable],
    ) -> Option<Action> {
        let [path, text, _, _, output] =
            Self::ordered_insert_submission(self.file_write_text_insert_fields()?, rows)?;
        for field in [path, text] {
            if let Input::Variable(id) = bindings.inputs.get(field.key)? {
                self.selected_declared_reference(field, variables, id)?;
            }
        }
        self.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)?;
        Action::catalog(FILE_WRITE_TEXT_ID, 1, bindings).ok()
    }
}
