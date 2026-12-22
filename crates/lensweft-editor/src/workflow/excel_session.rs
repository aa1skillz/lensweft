//! Exact inert Excel v1 binding shape. These checks do not create a workbook,
//! inspect cells or establish that the referenced session is live in this body.

use lensweft_catalog::{self as catalog, Choices, Effect, Field, FieldType, Kind, Role};

use crate::{Bindings, EditError, Id, Input, Scalar, Scope, Variable};

pub(crate) const CREATE_ID: &str = "excel.create";
pub(crate) const OPEN_ID: &str = "excel.open";
pub(crate) const LIST_SHEETS_ID: &str = "excel.list_sheets";
pub(crate) const READ_RANGE_ID: &str = "excel.read_range";
pub(crate) const CLOSE_ID: &str = "excel.close";
pub(crate) const VERSION: u32 = 1;

type DirectedField = (&'static str, Role, FieldType);
const CREATE_FIELDS: &[DirectedField] = &[("session", Role::Output, FieldType::ExcelSession)];
const OPEN_FIELDS: &[DirectedField] = &[
    ("path", Role::Input, FieldType::FilePath),
    ("read_only", Role::Input, FieldType::Boolean),
    ("session", Role::Output, FieldType::ExcelSession),
];
const LIST_SHEETS_FIELDS: &[DirectedField] = &[
    ("session", Role::VariableInput, FieldType::ExcelSession),
    ("sheets", Role::Output, FieldType::List),
];
const READ_RANGE_FIELDS: &[DirectedField] = &[
    ("session", Role::VariableInput, FieldType::ExcelSession),
    ("sheet", Role::Input, FieldType::Text),
    ("range", Role::Input, FieldType::Text),
    ("table", Role::Output, FieldType::DataTable),
];
const CLOSE_FIELDS: &[DirectedField] = &[
    ("session", Role::VariableInput, FieldType::ExcelSession),
    ("save", Role::Input, FieldType::Boolean),
];

/// Identifies the approved inert Excel authoring profiles by exact ID and version.
pub fn is_profile(id: &str, version: u32) -> bool {
    version == VERSION
        && matches!(
            id,
            CREATE_ID | OPEN_ID | LIST_SHEETS_ID | READ_RANGE_ID | CLOSE_ID
        )
}

/// Borrow exactly the supported action's signed ordered fields, never a
/// substitute by version, display name or shared field type.
pub fn excel_session_v1_fields(id: &str) -> Option<&'static [Field]> {
    let (effect, expected) = match id {
        CREATE_ID => (Effect::Conditional, CREATE_FIELDS),
        OPEN_ID => (Effect::Conditional, OPEN_FIELDS),
        LIST_SHEETS_ID => (Effect::Read, LIST_SHEETS_FIELDS),
        READ_RANGE_ID => (Effect::Read, READ_RANGE_FIELDS),
        CLOSE_ID => (Effect::Conditional, CLOSE_FIELDS),
        _ => return None,
    };
    let entry = catalog::resolve(id, Some(VERSION)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    (entry.id == id
        && action.version == VERSION
        && action.effect == effect
        && action.capabilities
            == if id == OPEN_ID {
                &["office.excel", "file.read"][..]
            } else {
                &["office.excel"][..]
            }
        && action.fields.len() == expected.len()
        && action
            .fields
            .iter()
            .zip(expected)
            .all(|(field, (key, role, ty))| {
                field.key == *key
                    && &field.role == role
                    && &field.ty == ty
                    // The Open descriptor historically marks read_only optional.
                    // The authoring profile below requires an explicit true.
                    && field.required == !(id == OPEN_ID && *key == "read_only")
                    && field.choices == Choices::Unspecified
            }))
    .then_some(action.fields)
}

enum ExcelBinding<'a> {
    Create {
        session: &'a Id,
    },
    Open {
        session: &'a Id,
        path: Option<&'a Id>,
    },
    ListSheets {
        session: &'a Id,
        sheets: &'a Id,
    },
    ReadRange {
        session: &'a Id,
        table: &'a Id,
    },
    Close {
        session: &'a Id,
    },
}

fn typed_bindings<'a>(
    id: &str,
    version: u32,
    bindings: &'a Bindings,
) -> Result<ExcelBinding<'a>, EditError> {
    use EditError::InvalidBinding;

    if !is_profile(id, version) {
        return Err(InvalidBinding);
    }
    let fields = excel_session_v1_fields(id).ok_or(InvalidBinding)?;
    let nonblank_text = |field: &Field| matches!(bindings.inputs.get(field.key), Some(Input::Text(value)) if !value.trim().is_empty());
    let output = |field: &Field| bindings.outputs.get(field.key).ok_or(InvalidBinding);
    let session_ref = |field: &Field| match bindings.inputs.get(field.key) {
        Some(Input::Variable(target)) => Ok(target),
        _ => Err(InvalidBinding),
    };
    match (id, fields, bindings.inputs.len(), bindings.outputs.len()) {
        (CREATE_ID, [session], 0, 1) => Ok(ExcelBinding::Create {
            session: output(session)?,
        }),
        (OPEN_ID, [path, read_only, session], 2, 1)
            if matches!(
                bindings.inputs.get(read_only.key),
                Some(Input::Boolean(true))
            ) =>
        {
            let session = output(session)?;
            let path = match bindings.inputs.get(path.key) {
                Some(Input::FilePath(value)) if !value.trim().is_empty() => None,
                Some(Input::Variable(id)) if id != session => Some(id),
                _ => return Err(InvalidBinding),
            };
            Ok(ExcelBinding::Open { session, path })
        }
        (LIST_SHEETS_ID, [session, sheets], 1, 1) => {
            let session = session_ref(session)?;
            let sheets = output(sheets)?;
            if session == sheets {
                return Err(InvalidBinding);
            }
            Ok(ExcelBinding::ListSheets { session, sheets })
        }
        (READ_RANGE_ID, [session, sheet, range, table], 3, 1)
            if nonblank_text(sheet) && nonblank_text(range) =>
        {
            let session = session_ref(session)?;
            let table = output(table)?;
            if session == table {
                return Err(InvalidBinding);
            }
            Ok(ExcelBinding::ReadRange { session, table })
        }
        (CLOSE_ID, [session, save], 2, 0)
            if matches!(bindings.inputs.get(save.key), Some(Input::Boolean(false))) =>
        {
            Ok(ExcelBinding::Close {
                session: session_ref(session)?,
            })
        }
        _ => Err(InvalidBinding),
    }
}

/// Exact binding mode and required/extra-row validation before declarations
/// are available. Sheet/Range are opaque nonblank Text, never parsed or rewritten.
pub(crate) fn validate_binding_shape(
    id: &str,
    version: u32,
    bindings: &Bindings,
) -> Result<(), EditError> {
    typed_bindings(id, version, bindings).map(|_| ())
}

pub(super) fn declared(
    variables: &[Variable],
    id: &Id,
    expected: Scalar,
    scopes: &[Scope],
) -> Result<(), EditError> {
    let mut matching = variables.iter().filter(|variable| &variable.id == id);
    let variable = matching.next().ok_or(EditError::InvalidBinding)?;
    if matching.next().is_some() || variable.ty != expected {
        return Err(EditError::InvalidBinding);
    }
    if !scopes.contains(&variable.scope) {
        return Err(EditError::InvalidScope);
    }
    Ok(())
}

/// Verify unique existing typed declarations. The lifecycle validator separately
/// checks an exact earlier producer, in-body order and Close retirement.
pub(crate) fn validate_bindings(
    id: &str,
    version: u32,
    bindings: &Bindings,
    variables: &[Variable],
) -> Result<(), EditError> {
    match typed_bindings(id, version, bindings)? {
        ExcelBinding::Create { session } | ExcelBinding::Close { session } => {
            declared(variables, session, Scalar::ExcelSession, &[Scope::Local])
        }
        ExcelBinding::Open { session, path } => {
            declared(variables, session, Scalar::ExcelSession, &[Scope::Local])?;
            if let Some(path) = path {
                declared(variables, path, Scalar::FilePath, &[Scope::Input])?;
            }
            Ok(())
        }
        ExcelBinding::ListSheets { session, sheets } => {
            declared(variables, session, Scalar::ExcelSession, &[Scope::Local])?;
            declared(
                variables,
                sheets,
                Scalar::List,
                &[Scope::Local, Scope::Output],
            )
        }
        ExcelBinding::ReadRange { session, table } => {
            declared(variables, session, Scalar::ExcelSession, &[Scope::Local])?;
            declared(
                variables,
                table,
                Scalar::DataTable,
                &[Scope::Local, Scope::Output],
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }

    fn declared_fixture(name: &str, ty: Scalar, scope: Scope) -> Variable {
        Variable {
            id: id(name),
            name: "Same display caption".into(),
            ty,
            scope,
        }
    }

    fn create() -> Bindings {
        let mut binding = Bindings::default();
        binding.outputs.insert("session".into(), id("book"));
        binding
    }

    fn read() -> Bindings {
        let mut binding = Bindings::default();
        binding.inputs.extend([
            ("session".into(), Input::Variable(id("book"))),
            ("sheet".into(), Input::Text(" Opaque e\u{301} ".into())),
            ("range".into(), Input::Text(" $A$1:B2\r\n".into())),
        ]);
        binding.outputs.insert("table".into(), id("target"));
        binding
    }

    fn close() -> Bindings {
        let mut binding = Bindings::default();
        binding.inputs.extend([
            ("session".into(), Input::Variable(id("book"))),
            ("save".into(), Input::Boolean(false)),
        ]);
        binding
    }

    #[test]
    fn excel_session_exact_profiles_preserve_required_directed_bindings() {
        let vars = [
            declared_fixture("book", Scalar::ExcelSession, Scope::Local),
            declared_fixture("target", Scalar::DataTable, Scope::Output),
        ];
        for (action, bindings, expected) in [
            (CREATE_ID, create(), CREATE_FIELDS),
            (READ_RANGE_ID, read(), READ_RANGE_FIELDS),
            (CLOSE_ID, close(), CLOSE_FIELDS),
        ] {
            assert!(is_profile(action, VERSION) && !is_profile(action, VERSION + 1));
            let fields = excel_session_v1_fields(action).unwrap();
            assert_eq!(fields.len(), expected.len());
            assert!(fields.iter().zip(expected).all(|(field, (key, role, ty))| {
                field.key == *key && &field.role == role && &field.ty == ty && field.required
            }));
            let original = bindings.clone();
            assert_eq!(validate_binding_shape(action, VERSION, &bindings), Ok(()));
            assert_eq!(validate_bindings(action, VERSION, &bindings, &vars), Ok(()));
            assert_eq!(bindings, original);
        }
        assert_eq!(
            read().inputs["range"],
            Input::Text(" $A$1:B2\r\n".into()),
            "authoring checks do not parse, normalize or trim the inert worksheet argument"
        );
        // V35 explicitly authorizes Open/List Sheets only. Retain refusal
        // for other exact Office profiles and unsupported wire variants.
        for unrelated in [
            "excel.read_cell",
            "excel.find_last_row",
            "excel.create_file",
            "excel.read_file",
        ] {
            assert!(!is_profile(unrelated, VERSION));
            assert!(excel_session_v1_fields(unrelated).is_none());
        }
    }

    #[test]
    fn open_list_sheets_require_explicit_policy_and_exact_declared_types() {
        let fields = excel_session_v1_fields(OPEN_ID).unwrap();
        assert_eq!(fields.len(), 3);
        assert!(
            !fields[1].required,
            "historical descriptor remains optional"
        );
        let mut binding = Bindings::default();
        binding
            .inputs
            .insert("path".into(), Input::Variable(id("path")));
        binding.outputs.insert("session".into(), id("book"));
        assert_eq!(
            validate_binding_shape(OPEN_ID, VERSION, &binding),
            Err(EditError::InvalidBinding)
        );
        binding
            .inputs
            .insert("read_only".into(), Input::Boolean(true));
        let vars = [
            declared_fixture("path", Scalar::FilePath, Scope::Input),
            declared_fixture("book", Scalar::ExcelSession, Scope::Local),
            declared_fixture("sheets", Scalar::List, Scope::Output),
        ];
        assert_eq!(validate_bindings(OPEN_ID, VERSION, &binding, &vars), Ok(()));
        let mut list = Bindings::default();
        list.inputs
            .insert("session".into(), Input::Variable(id("book")));
        list.outputs.insert("sheets".into(), id("sheets"));
        assert_eq!(
            validate_bindings(LIST_SHEETS_ID, VERSION, &list, &vars),
            Ok(())
        );
        let mut read_only = vars.clone();
        read_only[2].scope = Scope::Input;
        assert_eq!(
            validate_bindings(LIST_SHEETS_ID, VERSION, &list, &read_only),
            Err(EditError::InvalidScope)
        );
        list.outputs.insert("sheets".into(), id("book"));
        assert_eq!(
            validate_binding_shape(LIST_SHEETS_ID, VERSION, &list),
            Err(EditError::InvalidBinding)
        );
    }

    #[test]
    fn excel_session_rejects_missing_and_crossed_roles_and_non_literal_fields() {
        let invalid = Err(EditError::InvalidBinding);
        let mut create = create();
        create
            .inputs
            .insert("session".into(), Input::Text("book".into()));
        assert_eq!(validate_binding_shape(CREATE_ID, VERSION, &create), invalid);
        let mut close = close();
        for value in [
            Input::Boolean(true),
            Input::Text("false".into()),
            Input::Variable(id("book")),
        ] {
            close.inputs.insert("save".into(), value);
            assert_eq!(validate_binding_shape(CLOSE_ID, VERSION, &close), invalid);
        }
        close.inputs.remove("save");
        assert_eq!(validate_binding_shape(CLOSE_ID, VERSION, &close), invalid);
        close.inputs.insert("save".into(), Input::Boolean(false));
        close.outputs.insert("session".into(), id("book"));
        assert_eq!(validate_binding_shape(CLOSE_ID, VERSION, &close), invalid);

        let original = read();
        assert_eq!(validate_binding_shape(READ_RANGE_ID, 2, &original), invalid);
        let mut wrong = original.clone();
        wrong
            .inputs
            .insert("session".into(), Input::Text("book".into()));
        assert_eq!(
            validate_binding_shape(READ_RANGE_ID, VERSION, &wrong),
            invalid
        );
        for key in ["sheet", "range"] {
            for bad in [
                Input::Text(" \r\n\t".into()),
                Input::Variable(id("some_text")),
            ] {
                let mut wrong = original.clone();
                wrong.inputs.insert(key.into(), bad);
                assert_eq!(
                    validate_binding_shape(READ_RANGE_ID, VERSION, &wrong),
                    invalid
                );
            }
            let mut missing = original.clone();
            missing.inputs.remove(key);
            assert_eq!(
                validate_binding_shape(READ_RANGE_ID, VERSION, &missing),
                invalid
            );
        }
        for (key, target) in [("session", "target"), ("table", "book")] {
            let mut wrong = original.clone();
            wrong.outputs = [(key.into(), id(target))].into();
            assert_eq!(
                validate_binding_shape(READ_RANGE_ID, VERSION, &wrong),
                invalid
            );
        }
    }

    #[test]
    fn excel_session_requires_unique_existing_local_session_and_writable_table() {
        let session = declared_fixture("book", Scalar::ExcelSession, Scope::Local);
        let output = declared_fixture("target", Scalar::DataTable, Scope::Local);
        let binding = read();
        for wrong in [
            declared_fixture("book", Scalar::ExcelSession, Scope::Input),
            declared_fixture("book", Scalar::ExcelSession, Scope::Output),
        ] {
            for (action, candidate) in [
                (CREATE_ID, create()),
                (READ_RANGE_ID, read()),
                (CLOSE_ID, close()),
            ] {
                assert_eq!(
                    validate_bindings(
                        action,
                        VERSION,
                        &candidate,
                        &[wrong.clone(), output.clone()]
                    ),
                    Err(EditError::InvalidScope)
                );
            }
        }
        assert_eq!(
            validate_bindings(
                READ_RANGE_ID,
                VERSION,
                &binding,
                &[session.clone(), output.clone()]
            ),
            Ok(())
        );
        for (vars, reason) in [
            (vec![output.clone()], EditError::InvalidBinding),
            (vec![session.clone()], EditError::InvalidBinding),
            (
                vec![session.clone(), session.clone(), output.clone()],
                EditError::InvalidBinding,
            ),
            (
                vec![
                    declared_fixture("book", Scalar::Text, Scope::Local),
                    output.clone(),
                ],
                EditError::InvalidBinding,
            ),
            (
                vec![
                    session.clone(),
                    declared_fixture("target", Scalar::Record, Scope::Output),
                ],
                EditError::InvalidBinding,
            ),
            (
                vec![
                    session,
                    declared_fixture("target", Scalar::DataTable, Scope::Input),
                ],
                EditError::InvalidScope,
            ),
        ] {
            assert_eq!(
                validate_bindings(READ_RANGE_ID, VERSION, &binding, &vars),
                Err(reason)
            );
        }
    }
}
