//! Owner V36 versioned symbolic Excel metadata; no executor or effects.
//! The historical V1 rows remain the canonical lookup result. Any is a
//! descriptor constraint only, interpreted by the exact V2 Editor profiles.
use super::{lookup, Action, Choices, Effect, Entry, Field, FieldType, Kind, Role, Titles};
use std::sync::LazyLock;

pub const EXCEL_READ_CELL_ID: &str = "excel.read_cell";
pub const EXCEL_READ_CELL_TYPED_VERSION: u32 = 2;
pub const EXCEL_WRITE_CELL_ID: &str = "excel.write_cell";
pub const EXCEL_WRITE_CELL_TYPED_VERSION: u32 = 2;
pub const EXCEL_SET_PRINT_AREA_ID: &str = "excel.set_print_area";
pub const EXCEL_SET_PRINT_AREA_AUTHORING_VERSION: u32 = 2;
pub const EXCEL_PRINT_PAPER_CHOICES: &[&str] = &["a4", "letter"];

const fn field(key: &'static str, role: Role, ty: FieldType, choices: Choices) -> Field {
    Field {
        key,
        role,
        ty,
        required: true,
        choices,
    }
}
static READ_CELL_FIELDS: [Field; 4] = [
    field(
        "session",
        Role::VariableInput,
        FieldType::ExcelSession,
        Choices::Unspecified,
    ),
    field("sheet", Role::Input, FieldType::Text, Choices::Unspecified),
    field("cell", Role::Input, FieldType::Text, Choices::Unspecified),
    field("value", Role::Output, FieldType::Any, Choices::Unspecified),
];
static WRITE_CELL_FIELDS: [Field; 4] = [
    field(
        "session",
        Role::VariableInput,
        FieldType::ExcelSession,
        Choices::Unspecified,
    ),
    field("sheet", Role::Input, FieldType::Text, Choices::Unspecified),
    field("cell", Role::Input, FieldType::Text, Choices::Unspecified),
    field("value", Role::Input, FieldType::Any, Choices::Unspecified),
];
static PRINT_AREA_FIELDS: [Field; 4] = [
    field(
        "session",
        Role::VariableInput,
        FieldType::ExcelSession,
        Choices::Unspecified,
    ),
    field("sheet", Role::Input, FieldType::Text, Choices::Unspecified),
    field("range", Role::Input, FieldType::Text, Choices::Unspecified),
    field(
        "paper",
        Role::Input,
        FieldType::Text,
        Choices::Known(EXCEL_PRINT_PAPER_CHOICES),
    ),
];

fn versioned_metadata(id: &str, expected_effect: Effect, fields: &'static [Field]) -> Entry {
    let original = lookup(id).expect("approved existing Excel catalog identity");
    let Kind::Action(action) = &original.kind else {
        unreachable!("only existing action rows are versioned");
    };
    assert_eq!(action.version, 1);
    assert_eq!(action.effect, expected_effect);
    assert_eq!(action.capabilities, &["office.excel"]);
    assert_eq!(action.fields.len(), fields.len());
    for (old, new) in action.fields.iter().zip(fields) {
        assert_eq!(old.key, new.key);
        assert_eq!(old.role, new.role);
        assert_eq!(old.ty, new.ty);
        assert_eq!(old.required, new.required);
        if id == EXCEL_SET_PRINT_AREA_ID && new.key == "paper" {
            assert_eq!(old.choices, Choices::Unconfirmed);
        } else {
            assert_eq!(old.choices, new.choices);
        }
    }
    Entry {
        id: original.id,
        title: Titles {
            en: original.title.en,
            vi: original.title.vi,
        },
        aliases: original.aliases,
        icon: original.icon,
        group: original.group,
        subgroup: original.subgroup,
        subgroup_title: original.subgroup_title,
        kind: Kind::Action(Action {
            version: 2,
            effect: expected_effect,
            capabilities: action.capabilities,
            fields,
        }),
    }
}
static READ_CELL: LazyLock<Entry> =
    LazyLock::new(|| versioned_metadata(EXCEL_READ_CELL_ID, Effect::Read, &READ_CELL_FIELDS));
static WRITE_CELL: LazyLock<Entry> =
    LazyLock::new(|| versioned_metadata(EXCEL_WRITE_CELL_ID, Effect::Mutation, &WRITE_CELL_FIELDS));
static PRINT_AREA: LazyLock<Entry> = LazyLock::new(|| {
    versioned_metadata(
        EXCEL_SET_PRINT_AREA_ID,
        Effect::Mutation,
        &PRINT_AREA_FIELDS,
    )
});

pub(super) fn resolve_v2(id: &str, version: Option<u32>) -> Option<&'static Entry> {
    if version != Some(2) {
        return None;
    }
    match id {
        EXCEL_READ_CELL_ID => Some(&READ_CELL),
        EXCEL_WRITE_CELL_ID => Some(&WRITE_CELL),
        EXCEL_SET_PRINT_AREA_ID => Some(&PRINT_AREA),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{availability, resolve, Availability};

    #[test]
    fn exact_excel_v2_rows_keep_historical_v1_metadata_and_no_execution_authority() {
        for id in [
            EXCEL_READ_CELL_ID,
            EXCEL_WRITE_CELL_ID,
            EXCEL_SET_PRINT_AREA_ID,
        ] {
            let original = resolve(id, Some(1)).unwrap();
            let versioned = resolve(id, Some(2)).unwrap();
            assert!(std::ptr::eq(original, lookup(id).unwrap()));
            assert!(!std::ptr::eq(original, versioned));
            let (Kind::Action(old), Kind::Action(new)) = (&original.kind, &versioned.kind) else {
                panic!("exact Action");
            };
            assert_eq!(old.version, 1);
            assert_eq!(new.version, 2);
            assert_eq!(old.effect, new.effect);
            assert_eq!(old.capabilities, new.capabilities);
            assert!(!std::ptr::eq(&old.fields[3], &new.fields[3]));
            assert_eq!(availability(id, Some(2)), Availability::Unsupported);
            assert_eq!(availability(id, Some(3)), Availability::UnknownVersion);
        }
    }

    #[test]
    fn versioned_directed_fields_are_closed_and_paper_has_no_implicit_default() {
        let Kind::Action(read) = &resolve(EXCEL_READ_CELL_ID, Some(2)).unwrap().kind else {
            panic!()
        };
        assert_eq!(read.fields[3].role, Role::Output);
        assert_eq!(read.fields[3].ty, FieldType::Any);
        let Kind::Action(write) = &resolve(EXCEL_WRITE_CELL_ID, Some(2)).unwrap().kind else {
            panic!()
        };
        assert_eq!(write.fields[3].role, Role::Input);
        assert_eq!(write.fields[3].ty, FieldType::Any);
        let Kind::Action(paper) = &resolve(EXCEL_SET_PRINT_AREA_ID, Some(2)).unwrap().kind else {
            panic!()
        };
        assert!(paper.fields[3].required);
        assert_eq!(paper.fields[3].choices, Choices::Known(&["a4", "letter"]));
        let Kind::Action(legacy) = &resolve(EXCEL_SET_PRINT_AREA_ID, Some(1)).unwrap().kind else {
            panic!()
        };
        assert_eq!(legacy.fields[3].choices, Choices::Unconfirmed);
        assert_eq!(
            availability("excel.read_range", Some(2)),
            Availability::UnknownVersion
        );
    }
}
