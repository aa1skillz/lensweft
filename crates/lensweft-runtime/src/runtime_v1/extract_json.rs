//! Pure Extract JSON V2. The workflow planner proves typed earlier Json
//! availability and writable distinct destination; no host JSON input.
use crate::portable_text::Error;
use lensweft_catalog::{
    resolve, Choices, Effect, FieldType, Kind, Role, DATA_EXTRACT_JSON_ID,
    DATA_EXTRACT_JSON_POINTER_VERSION,
};
use lensweft_editor::{
    workflow::{
        json_pointer::{JsonPointer, PointerError},
        JsonLiteral, JsonValue,
    },
    Action, Id, Input,
};

enum Source<'a> {
    Literal(&'a JsonLiteral),
    Reference(&'a Id),
}

pub(super) struct ExtractJsonV2<'a> {
    source: Source<'a>,
    pointer: JsonPointer,
    destination: &'a Id,
}

fn refusal(error: PointerError) -> Error {
    match error {
        PointerError::TooLarge => Error::TooLarge,
        _ => Error::InvalidBinding,
    }
}

impl<'a> ExtractJsonV2<'a> {
    pub(super) fn admit(action: &'a Action) -> Result<Self, Error> {
        if (action.id(), action.version())
            != (DATA_EXTRACT_JSON_ID, DATA_EXTRACT_JSON_POINTER_VERSION)
        {
            return Err(Error::Unsupported);
        }
        let entry = resolve(action.id(), Some(action.version())).map_err(|_| Error::Unsupported)?;
        let Kind::Action(descriptor) = &entry.kind else {
            return Err(Error::Unsupported);
        };
        let expected = [
            (Role::Input, "value", FieldType::JSON),
            (Role::Input, "path", FieldType::Text),
            (Role::Output, "value", FieldType::JSON),
        ];
        if descriptor.effect != Effect::Pure
            || !descriptor.capabilities.is_empty()
            || descriptor.fields.len() != expected.len()
            || !expected.iter().all(|(role, key, ty)| {
                descriptor.fields.iter().any(|field| {
                    field.role == *role
                        && field.key == *key
                        && field.ty == *ty
                        && field.required
                        && field.choices == Choices::Unspecified
                })
            })
        {
            return Err(Error::Unsupported);
        }
        let Action::Catalog(node) = action else {
            return Err(Error::InvalidBinding);
        };
        let bindings = node.bindings();
        if bindings.inputs.len() != 2 || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        let destination = bindings.outputs.get("value").ok_or(Error::InvalidBinding)?;
        let Some(Input::Text(pointer)) = bindings.inputs.get("path") else {
            return Err(Error::InvalidBinding);
        };
        let pointer = JsonPointer::parse(pointer).map_err(refusal)?;
        let source = match bindings.inputs.get("value") {
            Some(Input::Json(value)) => {
                JsonPointer::check_literal(value).map_err(refusal)?;
                Source::Literal(value)
            }
            Some(Input::Variable(source)) if source != destination => Source::Reference(source),
            _ => return Err(Error::InvalidBinding),
        };
        Ok(Self {
            source,
            pointer,
            destination,
        })
    }

    pub(super) fn source_id(&self) -> Option<&'a Id> {
        match self.source {
            Source::Literal(_) => None,
            Source::Reference(id) => Some(id),
        }
    }

    pub(super) fn destination(&self) -> &'a Id {
        self.destination
    }

    /// Resolve reference only through the actual coordinator's run-local
    /// typed value, not a separate host map or generic serialized value.
    pub(super) fn execute(
        &self,
        referenced: Option<&JsonValue>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<JsonValue, Error> {
        check()?;
        let result = match (&self.source, referenced) {
            (Source::Literal(literal), None) => self.pointer.select_literal(literal),
            (Source::Reference(_), Some(value)) => self.pointer.select(value),
            _ => return Err(Error::InvalidBinding),
        };
        check()?;
        result.map_err(refusal)
    }
}
